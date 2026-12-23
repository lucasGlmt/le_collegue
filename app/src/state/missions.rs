use std::sync::Arc;

use client::{Api, Error};
use gpui::{Context, Entity, Task};
use protocol::{Colleague, Mission};
use uuid::Uuid;

use super::{Live, ask, is_waiting};

/// All missions, kept up to date.
pub struct Missions {
    api: Arc<dyn Api>,
    colleagues: Vec<Colleague>,
    general_unread: usize,
    /// `None` until they are known.
    missions: Option<Vec<Mission>>,
    error: Option<Error>,
    /// Stops when dropped.
    _refresh: Task<()>,
}

type Snapshot = (Vec<Colleague>, usize, Vec<Mission>);

impl Missions {
    pub fn new(api: Arc<dyn Api>, live: &Entity<Live>, cx: &mut Context<Self>) -> Self {
        // Holds at most one wake-up: enough, as everything is asked again.
        let (wake, woken) = async_channel::bounded(1);
        cx.subscribe(live, move |_, _, _, _| {
            let _ = wake.try_send(());
        })
        .detach();

        let refresh = cx.spawn(async move |this, cx| {
            while let Ok(snapshot) = this.update(cx, |this, cx| this.fetch(cx)) {
                let snapshot = snapshot.await;
                let updated = this.update(cx, |this, cx| this.apply(snapshot, cx));
                if updated.is_err() || woken.recv().await.is_err() {
                    break;
                }
            }
        });
        Self {
            api,
            colleagues: Vec::new(),
            general_unread: 0,
            missions: None,
            error: None,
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

    /// Number of missions that wait for the human.
    pub fn waiting(&self) -> usize {
        let missions = self.missions.iter().flatten();
        missions.filter(|mission| is_waiting(mission)).count()
    }

    /// Oldest first.
    pub fn colleagues(&self) -> &[Colleague] {
        &self.colleagues
    }

    /// How many messages of the general channel are unread.
    pub fn general_unread(&self) -> usize {
        self.general_unread
    }

    pub fn colleague_name(&self, id: Uuid) -> Option<&str> {
        let colleague = self
            .colleagues
            .iter()
            .find(|colleague| colleague.id == id)?;
        Some(&colleague.name)
    }

    /// Why missions may be outdated.
    pub fn error(&self) -> Option<&Error> {
        self.error.as_ref()
    }

    fn fetch(&self, cx: &Context<Self>) -> Task<Result<Snapshot, Error>> {
        ask(&self.api, cx, |api| {
            Ok((api.colleagues()?, api.general_unread()?, api.missions()?))
        })
    }

    fn apply(&mut self, snapshot: Result<Snapshot, Error>, cx: &mut Context<Self>) {
        match snapshot {
            Ok((colleagues, general_unread, missions)) => {
                self.general_unread = general_unread;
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

        let ada = demo.create_colleague("Ada").unwrap();
        demo.create_mission(ada.id, "Test").unwrap();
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
            assert_eq!(missions.waiting(), 2);
            let sorted = missions.sorted().unwrap();
            let waiting: Vec<_> = sorted.iter().map(|mission| is_waiting(mission)).collect();
            assert_eq!(waiting, [true, true, false, false, false, false, false]);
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
