use std::sync::Arc;

use client::{Api, Error};
use gpui::{App, Context, Entity, EventEmitter, Task};
use protocol::{Action, Entry, Mission, Note, State, Update};
use uuid::Uuid;

use super::{Live, ask, trust};
use crate::computer::Approved;

/// How much of the end of the journal is shown, and added each time more is
/// wanted.
const JOURNAL_LEN: usize = 50;

/// A mission with its journal and notes, kept up to date.
pub struct OpenMission {
    api: Arc<dyn Api>,
    id: Uuid,
    /// `None` until it is known.
    details: Option<Details>,
    error: Option<Error>,
    is_acting: bool,
    /// How many entries of the journal are wanted.
    shown: usize,
    outdated: async_channel::Sender<()>,
    /// Changes when an action starts or ends: what was asked before that is
    /// outdated.
    revision: usize,
    /// Stops when dropped.
    _refresh: Task<()>,
}

pub struct Details {
    pub mission: Mission,
    /// Newest first.
    pub journal: Vec<Entry>,
    pub notes: Vec<Note>,
}

/// What the human can do to a mission.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// Run in order, until one fails.
    Act(Vec<Action>),
    /// Approve reading a page, and let all agents read its site from now on.
    Trust { site: String, request: usize },
    /// Give it to a colleague, or to nobody.
    Assign(Option<Uuid>),
    /// Rely on this model, or on the one of its colleague.
    Model(Option<String>),
}

impl Change {
    /// The command that this lets run here, if any, in a mission as it is shown.
    pub(super) fn approved(&self, mission: Option<&Mission>, cx: &App) -> Option<Approved> {
        match self {
            Self::Act(actions) => Approved::by(actions.iter(), mission?, cx),
            _ => None,
        }
    }

    pub(super) fn apply(&self, api: &dyn Api, id: Uuid) -> Result<(), Error> {
        match self {
            Self::Act(actions) => actions
                .iter()
                .try_for_each(|action| api.act(id, action).map(drop)),
            Self::Trust { site, request } => trust(api, id, site, *request).map(drop),
            Self::Assign(colleague) => api.assign(id, *colleague).map(drop),
            Self::Model(model) => api.set_mission_model(id, model.as_deref()).map(drop),
        }
    }
}

/// Emitted once a change is done, or failed.
pub struct Changed {
    pub change: Change,
    pub result: Result<(), Error>,
}

impl EventEmitter<Changed> for OpenMission {}

impl OpenMission {
    pub fn new(api: Arc<dyn Api>, live: &Entity<Live>, id: Uuid, cx: &mut Context<Self>) -> Self {
        // Holds at most one wake-up: enough, as everything is asked again.
        let (wake, woken) = async_channel::bounded(1);
        let outdated = wake.clone();
        let refreshed = wake.clone();
        cx.subscribe(live, move |_, _, update, _| {
            if matches!(update, Update::Everything) || *update == (Update::Mission { id }) {
                let _ = wake.try_send(());
            }
        })
        .detach();

        let refresh = cx.spawn(async move |this, cx| {
            while let Ok((revision, details)) = this.update(cx, |this, cx| {
                let shown = this.shown;
                let details = ask(&this.api, cx, move |api| fetch(api, id, shown));
                (this.revision, details)
            }) {
                let details = details.await;
                let updated = this.update(cx, |this, cx| {
                    if this.revision == revision {
                        this.apply(details, cx);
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
            id,
            details: None,
            error: None,
            is_acting: false,
            shown: JOURNAL_LEN,
            outdated: refreshed,
            revision: 0,
            _refresh: refresh,
        }
    }

    /// `None` until they are known.
    pub fn details(&self) -> Option<&Details> {
        self.details.as_ref()
    }

    /// Identifies what the agent waits for, if anything.
    pub fn pending_request(&self) -> Option<usize> {
        pending_request(&self.details.as_ref()?.mission)
    }

    /// Why the mission may be outdated.
    pub fn error(&self) -> Option<&Error> {
        self.error.as_ref()
    }

    /// Whether an action is in progress: others are ignored until it ends.
    pub fn is_acting(&self) -> bool {
        self.is_acting
    }

    /// Shows more of the journal.
    pub fn show_older(&mut self, cx: &mut Context<Self>) {
        self.shown += JOURNAL_LEN;
        // What is being asked has fewer entries.
        self.revision += 1;
        // Fails if it is already planned.
        let _ = self.outdated.try_send(());
        cx.notify();
    }

    /// Changes the mission, then emits [`Changed`]. This goes on even if the
    /// mission is closed meanwhile.
    pub fn change(&mut self, change: Change, cx: &mut Context<Self>) {
        if self.is_acting {
            return;
        }
        self.is_acting = true;
        self.revision += 1;
        cx.notify();

        let (id, shown) = (self.id, self.shown);
        let mission = self.details.as_ref().map(|details| &details.mission);
        let approved = change.approved(mission, cx);
        let own = Arc::clone(&self.api);
        let outcome = ask(&self.api, cx, move |api| {
            let result = change.apply(api, id);
            if let Some(approved) = approved.filter(|_| result.is_ok()) {
                approved.start(own);
            }
            Ok((Changed { change, result }, fetch(api, id, shown)))
        });
        cx.spawn(async move |this, cx| {
            let Ok((changed, details)) = outcome.await else {
                return;
            };
            // Fails if the mission was closed.
            let _ = this.update(cx, |this, cx| {
                this.is_acting = false;
                this.revision += 1;
                this.apply(details, cx);
                cx.emit(changed);
            });
        })
        .detach();
    }

    fn apply(&mut self, details: Result<Details, Error>, cx: &mut Context<Self>) {
        match details {
            Ok(details) => {
                self.details = Some(details);
                self.error = None;
            }
            // What is already known stays visible.
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }
}

/// Identifies what a mission waits for, if anything: its position in the journal.
pub fn pending_request(mission: &Mission) -> Option<usize> {
    match mission.state {
        State::AwaitingApproval { request, .. } | State::AwaitingAnswer { request, .. } => {
            Some(request)
        }
        _ => None,
    }
}

fn fetch(api: &dyn Api, id: Uuid, shown: usize) -> Result<Details, Error> {
    let mission = api.mission(id)?;
    let mut from = Some(mission.journal_len.saturating_sub(shown));
    let mut journal = Vec::new();
    // The API gives it by pages.
    while let Some(position) = from {
        let page = api.journal(id, position)?;
        journal.extend(page.entries);
        from = page.next;
    }
    journal.reverse();
    Ok(Details {
        mission,
        journal,
        notes: api.notes(id)?,
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use client::Demo;
    use gpui::{AppContext, TestAppContext};
    use protocol::MissionStatus;

    use super::*;

    fn open_live(
        demo: &Arc<Demo>,
        index: usize,
        cx: &mut TestAppContext,
    ) -> (Entity<OpenMission>, Entity<Live>) {
        let id = demo.missions().unwrap()[index].id;
        let live = cx.new(|_| Live::silent());
        let mission = cx.new(|cx| OpenMission::new(demo.clone(), &live, id, cx));
        cx.run_until_parked();
        (mission, live)
    }

    fn open(demo: &Arc<Demo>, index: usize, cx: &mut TestAppContext) -> Entity<OpenMission> {
        open_live(demo, index, cx).0
    }

    #[gpui::test]
    fn end_of_the_journal_is_shown(cx: &mut TestAppContext) {
        let mission = open(&Arc::new(Demo::new()), 2, cx);
        mission.read_with(cx, |mission, _| {
            let details = mission.details().unwrap();
            assert_eq!(details.mission.journal_len, 80);
            let positions: Vec<_> = details.journal.iter().map(|entry| entry.position).collect();
            assert_eq!(positions, (30..80).rev().collect::<Vec<_>>());
        });

        mission.update(cx, |mission, cx| mission.show_older(cx));
        cx.run_until_parked();
        mission.read_with(cx, |mission, _| {
            let journal = &mission.details().unwrap().journal;
            let positions: Vec<_> = journal.iter().map(|entry| entry.position).collect();
            assert_eq!(positions, (0..80).rev().collect::<Vec<_>>());
        });
    }

    #[gpui::test]
    fn actions_run_once_and_in_order(cx: &mut TestAppContext) {
        let mission = open(&Arc::new(Demo::new()), 5, cx);
        mission.update(cx, |mission, cx| {
            mission.change(Change::Act(vec![Action::Submit, Action::Activate]), cx);
            assert!(mission.is_acting());
            // Such as a double click.
            mission.change(Change::Act(vec![Action::Cancel]), cx);
        });
        cx.run_until_parked();
        mission.read_with(cx, |mission, _| {
            let status = mission.details().unwrap().mission.status;
            assert_eq!(status, MissionStatus::Active);
            assert!(!mission.is_acting() && mission.error().is_none());
        });
    }

    #[gpui::test]
    fn outcome_of_each_change_is_told(cx: &mut TestAppContext) {
        let mission = open(&Arc::new(Demo::new()), 4, cx);
        let results = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&results);
        cx.update(|cx| {
            cx.subscribe(&mission, move |_, changed: &Changed, _| {
                log.borrow_mut().push(changed.result.is_ok());
            })
            .detach();
        });
        for action in [Action::Submit, Action::Resume] {
            mission.update(cx, |mission, cx| {
                mission.change(Change::Act(vec![action]), cx);
            });
            cx.run_until_parked();
        }
        assert_eq!(*results.borrow(), [false, true]);
    }

    #[gpui::test]
    fn action_survives_closing(cx: &mut TestAppContext) {
        let demo = Arc::new(Demo::new());
        let mission = open(&demo, 4, cx);
        mission.update(cx, |mission, cx| {
            mission.change(Change::Act(vec![Action::Resume]), cx)
        });
        drop(mission);
        cx.run_until_parked();
        let status = demo.missions().unwrap()[4].status;
        assert_eq!(status, MissionStatus::Active);
    }

    #[gpui::test]
    fn only_its_own_changes_refresh_it(cx: &mut TestAppContext) {
        let demo = Arc::new(Demo::new());
        let (mission, live) = open_live(&demo, 4, cx);
        let id = demo.missions().unwrap()[4].id;
        demo.act(id, &Action::Resume).unwrap();

        let mut status_after = |update| {
            live.update(cx, |_, cx| cx.emit(update));
            cx.run_until_parked();
            mission.read_with(cx, |mission, _| mission.details().unwrap().mission.status)
        };
        let other = Update::Mission { id: Uuid::nil() };
        assert_eq!(status_after(other), MissionStatus::Paused);
        assert_eq!(status_after(Update::Mission { id }), MissionStatus::Active);
    }
}
