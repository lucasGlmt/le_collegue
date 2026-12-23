use std::sync::Arc;

use client::{Api, Error};
use gpui::{Context, Task};
use protocol::{Colleague, Mission, State};
use uuid::Uuid;

use super::{REFRESH, ask};

/// All missions, kept up to date.
pub struct Missions {
    api: Arc<dyn Api>,
    colleagues: Vec<Colleague>,
    /// `None` until they are known.
    missions: Option<Vec<Mission>>,
    error: Option<Error>,
    /// Stops when dropped.
    _refresh: Task<()>,
}

type Snapshot = (Vec<Colleague>, Vec<Mission>);

impl Missions {
    pub fn new(api: Arc<dyn Api>, cx: &mut Context<Self>) -> Self {
        let refresh = cx.spawn(async move |this, cx| {
            while let Ok(snapshot) = this.update(cx, |this, cx| this.fetch(cx)) {
                let snapshot = snapshot.await;
                if this
                    .update(cx, |this, cx| this.apply(snapshot, cx))
                    .is_err()
                {
                    break;
                }
                cx.background_executor().timer(REFRESH).await;
            }
        });
        Self {
            api,
            colleagues: Vec::new(),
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
            Ok((api.colleagues()?, api.missions()?))
        })
    }

    fn apply(&mut self, snapshot: Result<Snapshot, Error>, cx: &mut Context<Self>) {
        match snapshot {
            Ok((colleagues, missions)) => {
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

fn is_waiting(mission: &Mission) -> bool {
    matches!(
        mission.state,
        State::AwaitingApproval { .. } | State::AwaitingAnswer { .. }
    )
}

#[cfg(test)]
mod tests {
    use client::{Demo, Http};
    use gpui::{AppContext, TestAppContext};

    use super::*;

    #[gpui::test]
    fn missions_are_refreshed(cx: &mut TestAppContext) {
        let demo = Arc::new(Demo::empty());
        let missions = cx.new(|cx| Missions::new(demo.clone(), cx));
        missions.read_with(cx, |missions, _| assert!(missions.sorted().is_none()));
        cx.run_until_parked();
        missions.read_with(cx, |missions, _| {
            assert!(missions.sorted().unwrap().is_empty());
        });

        let ada = demo.create_colleague("Ada").unwrap();
        demo.create_mission(ada.id, "Test").unwrap();
        cx.background_executor.advance_clock(REFRESH);
        cx.run_until_parked();
        missions.read_with(cx, |missions, _| {
            assert_eq!(missions.sorted().unwrap().len(), 1);
            assert_eq!(missions.colleague_name(ada.id), Some("Ada"));
        });
    }

    #[gpui::test]
    fn those_that_wait_come_first(cx: &mut TestAppContext) {
        let missions = cx.new(|cx| Missions::new(Arc::new(Demo::new()), cx));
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
        let missions = cx.new(|cx| Missions::new(Arc::new(nobody), cx));
        cx.run_until_parked();
        missions.read_with(cx, |missions, _| {
            assert!(matches!(missions.error(), Some(Error::Unreachable(_))));
            assert!(missions.sorted().is_none());
        });
    }
}
