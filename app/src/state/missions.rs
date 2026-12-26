use std::sync::Arc;

use client::{Api, Error};
use gpui::{App, Context, Entity, Task};
use jiff::Timestamp;
use jiff::civil::Time;
use protocol::{Action, BudgetAlert, Colleague, GeneralChannel, Leave, Mission, Model, Sprint};
use uuid::Uuid;

use super::{Change, Live, ask, is_over, is_waiting, is_working};

/// All missions, kept up to date.
pub struct Missions {
    api: Arc<dyn Api>,
    colleagues: Vec<Colleague>,
    general: GeneralChannel,
    /// Those that colleagues can rely on.
    models: Vec<Model>,
    /// `None` until they are known.
    missions: Option<Vec<Mission>>,
    error: Option<Error>,
    /// Changes when a colleague is added, changed or deleted: what was asked before that is
    /// outdated.
    revision: usize,
    /// Stops when dropped.
    _refresh: Task<()>,
}

type Snapshot = (Vec<Colleague>, GeneralChannel, Vec<Mission>, Vec<Model>);

impl Missions {
    pub fn new(api: Arc<dyn Api>, live: &Entity<Live>, cx: &mut Context<Self>) -> Self {
        // Holds at most one wake-up: enough, as everything is asked again.
        let (wake, woken) = async_channel::bounded(1);
        let outdated = wake.clone();
        cx.subscribe(live, move |_, _, _, _| {
            let _ = wake.try_send(());
        })
        .detach();

        let refresh = cx.spawn(async move |this, cx| {
            while let Ok((revision, snapshot)) =
                this.update(cx, |this, cx| (this.revision, this.fetch(cx)))
            {
                let snapshot = snapshot.await;
                let updated = this.update(cx, |this, cx| {
                    if this.revision == revision {
                        this.apply(snapshot, cx);
                    } else {
                        let _ = outdated.try_send(());
                    }
                });
                if updated.is_err() || woken.recv().await.is_err() {
                    break;
                }
            }
        });
        Self {
            api,
            colleagues: Vec::new(),
            general: GeneralChannel::default(),
            models: Vec::new(),
            missions: None,
            error: None,
            revision: 0,
            _refresh: refresh,
        }
    }

    /// Those that wait for the human first, then the newest. `None` until they
    /// are known.
    pub fn sorted(&self) -> Option<Vec<&Mission>> {
        let mut missions: Vec<_> = self.missions.as_ref()?.iter().rev().collect();
        missions.sort_by_key(|mission| !is_waiting(mission));
        Some(missions)
    }

    /// The objective of a mission, if it is known.
    pub fn objective(&self, id: Uuid) -> Option<&str> {
        Some(&self.mission(id)?.objective)
    }

    pub fn mission(&self, id: Uuid) -> Option<&Mission> {
        let mut missions = self.missions.iter().flatten();
        missions.find(|mission| mission.id == id)
    }

    /// The sprint that a colleague is working on, in its conversation or a mission.
    pub fn busy(&self, colleague: Uuid) -> Option<&Sprint> {
        let conversation = self.colleague(colleague).map(|c| &c.conversation);
        let missions = self.missions.iter().flatten();
        conversation
            .into_iter()
            .chain(missions.filter(|mission| mission.colleague_id == Some(colleague)))
            .filter(|mission| is_working(mission))
            .find_map(|mission| mission.sprint.as_ref())
    }

    /// The missions and conversations that wait for the human.
    pub fn all_waiting(&self) -> Vec<&Mission> {
        let conversations = self.colleagues.iter().map(|it| &it.conversation);
        let missions = self.missions.iter().flatten();
        let all = conversations.chain(missions);
        all.filter(|mission| is_waiting(mission)).collect()
    }

    /// When a mission asked something. `None` if this is not known.
    pub fn asked_at(
        &self,
        id: Uuid,
        request: usize,
        cx: &App,
    ) -> Task<Result<Option<Timestamp>, Error>> {
        ask(&self.api, cx, move |api| {
            let page = api.journal(id, request)?;
            Ok(page.entries.first().map(|entry| entry.at))
        })
    }

    /// Changes a mission or a conversation. The result is known here as soon as this ends.
    pub fn change(
        &self,
        id: Uuid,
        change: Change,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Error>> {
        let approved = change.approved(super::find(self, id), cx);
        let own = Arc::clone(&self.api);
        let changed = ask(&self.api, cx, move |api| {
            change.apply(api, id)?;
            if let Some(approved) = approved {
                approved.start(own);
            }
            api.mission(id)
        });
        cx.spawn(async move |this, cx| {
            let mission = changed.await?;
            // Fails if the app was closed.
            let _ = this.update(cx, |this, cx| {
                let conversations = this.colleagues.iter_mut().map(|it| &mut it.conversation);
                let missions = this.missions.iter_mut().flatten();
                let known = conversations.chain(missions).find(|known| known.id == id);
                if let Some(known) = known {
                    *known = mission;
                }
                this.revision += 1;
                cx.notify();
            });
            Ok(())
        })
    }

    /// Oldest first.
    pub fn colleagues(&self) -> &[Colleague] {
        &self.colleagues
    }

    /// The models that colleagues can rely on.
    pub fn models(&self) -> &[Model] {
        &self.models
    }

    /// How many messages of the general channel are unread.
    pub fn general_unread(&self) -> usize {
        self.general.unread
    }

    /// Tells that the budget of the month is almost spent, or is spent.
    pub fn budget_alert(&self) -> Option<BudgetAlert> {
        self.general.budget
    }

    /// Whether all colleagues are on leave because the human did nothing for long.
    pub fn is_everyone_away(&self) -> bool {
        self.general.away
    }

    pub fn colleague(&self, id: Uuid) -> Option<&Colleague> {
        self.colleagues.iter().find(|colleague| colleague.id == id)
    }

    pub fn colleague_name(&self, id: Uuid) -> Option<&str> {
        Some(&self.colleague(id)?.name)
    }

    /// Whatever the case, as in mentions.
    pub fn is_name_taken(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        let mut colleagues = self.colleagues.iter();
        colleagues.any(|colleague| colleague.name.to_lowercase() == name)
    }

    /// Adds a colleague. It is known here as soon as this ends.
    pub fn create_colleague(
        &self,
        name: String,
        instructions: String,
        model: Option<String>,
        cx: &mut Context<Self>,
    ) -> Task<Result<Colleague, Error>> {
        self.save(cx, move |api| {
            api.create_colleague(&name, &instructions, model.as_deref())
        })
    }

    /// Replaces the instructions of a colleague, when it makes its daily round, and its model.
    pub fn configure(
        &self,
        colleague: &Colleague,
        instructions: String,
        round: Option<Time>,
        model: Option<String>,
        cx: &mut Context<Self>,
    ) -> Task<Result<Colleague, Error>> {
        let id = colleague.id;
        // Choosing the same time again could cancel the round of today.
        let is_same_round = colleague.round == round;
        let is_same_model = colleague.model == model;
        self.save(cx, move |api| {
            let mut saved = api.instruct(id, &instructions)?;
            if !is_same_round {
                saved = api.set_round(id, round)?;
            }
            if !is_same_model {
                saved = api.set_model(id, model.as_deref())?;
            }
            Ok(saved)
        })
    }

    /// Puts a colleague on leave, or ends its leave. It is known here as soon as this ends.
    pub fn set_leave(
        &self,
        id: Uuid,
        leave: Option<Leave>,
        cx: &mut Context<Self>,
    ) -> Task<Result<Colleague, Error>> {
        self.save(cx, move |api| api.set_leave(id, leave))
    }

    fn save(
        &self,
        cx: &mut Context<Self>,
        save: impl FnOnce(&dyn Api) -> Result<Colleague, Error> + Send + 'static,
    ) -> Task<Result<Colleague, Error>> {
        let saved = ask(&self.api, cx, save);
        cx.spawn(async move |this, cx| {
            let colleague = saved.await?;
            // Fails if the app was closed.
            let _ = this.update(cx, |this, cx| {
                let mut known = this.colleagues.iter_mut();
                match known.find(|known| known.id == colleague.id) {
                    Some(known) => *known = colleague.clone(),
                    None => this.colleagues.push(colleague.clone()),
                }
                this.revision += 1;
                cx.notify();
            });
            Ok(colleague)
        })
    }

    /// Chooses the model of a conversation, or `None` for the one of its colleague. It is
    /// known here as soon as this ends.
    pub fn choose_model(
        &self,
        conversation: Uuid,
        model: Option<String>,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Error>> {
        let saved = ask(&self.api, cx, move |api| {
            api.set_mission_model(conversation, model.as_deref())
        });
        cx.spawn(async move |this, cx| {
            let mission = saved.await?;
            // Fails if the app was closed.
            let _ = this.update(cx, |this, cx| {
                let mut conversations = this.colleagues.iter_mut().map(|c| &mut c.conversation);
                if let Some(known) = conversations.find(|known| known.id == mission.id) {
                    *known = mission;
                }
                this.revision += 1;
                cx.notify();
            });
            Ok(())
        })
    }

    /// Gives a new mission to a colleague and starts it. If it can't be started, it
    /// is returned as it is, and can be started later.
    pub fn start_mission(
        &self,
        colleague: Uuid,
        objective: String,
        model: Option<String>,
        cx: &mut Context<Self>,
    ) -> Task<Result<Mission, Error>> {
        ask(&self.api, cx, move |api| {
            let mut mission = api.create_mission(colleague, &objective, model.as_deref())?;
            for action in [Action::Submit, Action::Activate] {
                match api.act(mission.id, &action) {
                    Ok(changed) => mission = changed,
                    Err(_) => break,
                }
            }
            Ok(mission)
        })
    }

    /// Deletes a colleague. It is forgotten here as soon as this ends.
    pub fn delete_colleague(&self, id: Uuid, cx: &mut Context<Self>) -> Task<Result<(), Error>> {
        let deleted = ask(&self.api, cx, move |api| api.delete_colleague(id));
        cx.spawn(async move |this, cx| {
            deleted.await?;
            // Fails if the app was closed.
            let _ = this.update(cx, |this, cx| {
                this.colleagues.retain(|colleague| colleague.id != id);
                let missions = this.missions.iter_mut().flatten();
                for mission in missions.filter(|m| m.colleague_id == Some(id)) {
                    mission.colleague_id = None;
                }
                this.revision += 1;
                cx.notify();
            });
            Ok(())
        })
    }

    /// Number of missions of a colleague that are not over.
    pub fn count_ongoing(&self, colleague: Uuid) -> usize {
        let missions = self.missions.iter().flatten();
        missions
            .filter(|mission| mission.colleague_id == Some(colleague) && !is_over(mission))
            .count()
    }

    /// Why missions may be outdated.
    pub fn error(&self) -> Option<&Error> {
        self.error.as_ref()
    }

    fn fetch(&self, cx: &Context<Self>) -> Task<Result<Snapshot, Error>> {
        ask(&self.api, cx, |api| {
            let (colleagues, general, missions) =
                (api.colleagues()?, api.general_channel()?, api.missions()?);
            // A server of a previous version offers no choice.
            Ok((
                colleagues,
                general,
                missions,
                api.models().unwrap_or_default(),
            ))
        })
    }

    fn apply(&mut self, snapshot: Result<Snapshot, Error>, cx: &mut Context<Self>) {
        match snapshot {
            Ok((colleagues, general, missions, models)) => {
                self.models = models;
                self.general = general;
                self.colleagues = colleagues;
                self.missions = Some(missions);
                self.error = None;
            }
            // What is already known stays visible.
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use client::{Demo, Http};
    use gpui::{AppContext, TestAppContext};

    use protocol::Update;

    use super::*;

    #[gpui::test]
    fn missions_are_refreshed(cx: &mut TestAppContext) {
        let demo = Arc::new(Demo::empty());
        let live = cx.new(|_| Live::silent());
        let missions = cx.new(|cx| Missions::new(demo.clone(), &live, cx));
        missions.read_with(cx, |missions, _| assert!(missions.sorted().is_none()));
        cx.run_until_parked();
        missions.read_with(cx, |missions, _| {
            assert!(missions.sorted().unwrap().is_empty());
        });

        let ada = demo.create_colleague("Ada", "", None).unwrap();
        demo.create_mission(ada.id, "Test", None).unwrap();
        live.update(cx, |_, cx| cx.emit(Update::Everything));
        cx.run_until_parked();
        missions.read_with(cx, |missions, _| {
            assert_eq!(missions.sorted().unwrap().len(), 1);
            assert_eq!(missions.colleague_name(ada.id), Some("Ada"));
        });
    }

    #[gpui::test]
    fn those_that_wait_come_first(cx: &mut TestAppContext) {
        let live = cx.new(|_| Live::silent());
        let missions = cx.new(|cx| Missions::new(Arc::new(Demo::new()), &live, cx));
        cx.run_until_parked();
        missions.read_with(cx, |missions, _| {
            assert_eq!(missions.all_waiting().len(), 3);
            let sorted = missions.sorted().unwrap();
            let waiting: Vec<_> = sorted.iter().map(|mission| is_waiting(mission)).collect();
            assert_eq!(
                waiting,
                [true, true, false, false, false, false, false, false, false]
            );
        });
    }

    #[gpui::test]
    fn errors_are_kept(cx: &mut TestAppContext) {
        let nobody = Http::new("127.0.0.1:1", "token").unwrap();
        let live = cx.new(|_| Live::silent());
        let missions = cx.new(|cx| Missions::new(Arc::new(nobody), &live, cx));
        cx.run_until_parked();
        missions.read_with(cx, |missions, _| {
            assert!(matches!(missions.error(), Some(Error::Unreachable(_))));
            assert!(missions.sorted().is_none());
        });
    }
}
