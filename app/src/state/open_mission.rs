use std::sync::Arc;

use client::{Api, Error};
use gpui::{Context, Task};
use protocol::{Action, Entry, Mission, Note, State};
use uuid::Uuid;

use super::{REFRESH, ask};

/// Only the end of the journal is shown.
const JOURNAL_LEN: usize = 50;

/// A mission with its journal and notes, kept up to date.
pub struct OpenMission {
    api: Arc<dyn Api>,
    id: Uuid,
    /// `None` until it is known.
    details: Option<Details>,
    error: Option<Error>,
    action_error: Option<Error>,
    is_acting: bool,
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

impl OpenMission {
    pub fn new(api: Arc<dyn Api>, id: Uuid, cx: &mut Context<Self>) -> Self {
        let refresh = cx.spawn(async move |this, cx| {
            while let Ok((revision, details)) = this.update(cx, |this, cx| {
                let details = ask(&this.api, cx, move |api| fetch(api, id));
                (this.revision, details)
            }) {
                let details = details.await;
                let updated = this.update(cx, |this, cx| {
                    if this.revision == revision {
                        this.apply(details, cx);
                    }
                });
                if updated.is_err() {
                    break;
                }
                cx.background_executor().timer(REFRESH).await;
            }
        });
        Self {
            api,
            id,
            details: None,
            error: None,
            action_error: None,
            is_acting: false,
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
        match self.details.as_ref()?.mission.state {
            State::AwaitingApproval { request, .. } | State::AwaitingAnswer { request, .. } => {
                Some(request)
            }
            _ => None,
        }
    }

    /// Why the last action failed or, failing that, why the mission may be
    /// outdated.
    pub fn error(&self) -> Option<&Error> {
        self.action_error.as_ref().or(self.error.as_ref())
    }

    /// Whether an action is in progress: others are ignored until it ends.
    pub fn is_acting(&self) -> bool {
        self.is_acting
    }

    /// Runs `actions` in order, until one fails. They go on even if the mission
    /// is closed meanwhile.
    pub fn act(&mut self, actions: Vec<Action>, cx: &mut Context<Self>) {
        if self.is_acting {
            return;
        }
        self.is_acting = true;
        self.revision += 1;
        self.action_error = None;
        cx.notify();

        let id = self.id;
        let outcome = ask(&self.api, cx, move |api| {
            let result = actions
                .iter()
                .try_for_each(|action| api.act(id, action).map(drop));
            Ok((result, fetch(api, id)))
        });
        cx.spawn(async move |this, cx| {
            let Ok((result, details)) = outcome.await else {
                return;
            };
            // Fails if the mission was closed.
            let _ = this.update(cx, |this, cx| {
                this.is_acting = false;
                this.revision += 1;
                this.action_error = result.err();
                this.apply(details, cx);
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

fn fetch(api: &dyn Api, id: Uuid) -> Result<Details, Error> {
    let mission = api.mission(id)?;
    let from = mission.journal_len.saturating_sub(JOURNAL_LEN);
    let mut journal = api.journal(id, from)?.entries;
    journal.reverse();
    Ok(Details {
        mission,
        journal,
        notes: api.notes(id)?,
    })
}

#[cfg(test)]
mod tests {
    use client::Demo;
    use gpui::{AppContext, Entity, TestAppContext};
    use protocol::MissionStatus;

    use super::*;

    fn open(demo: &Arc<Demo>, index: usize, cx: &mut TestAppContext) -> Entity<OpenMission> {
        let id = demo.missions().unwrap()[index].id;
        let mission = cx.new(|cx| OpenMission::new(demo.clone(), id, cx));
        cx.run_until_parked();
        mission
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
    }

    #[gpui::test]
    fn actions_run_once_and_in_order(cx: &mut TestAppContext) {
        let mission = open(&Arc::new(Demo::new()), 5, cx);
        mission.update(cx, |mission, cx| {
            mission.act(vec![Action::Submit, Action::Activate], cx);
            assert!(mission.is_acting());
            // Such as a double click.
            mission.act(vec![Action::Cancel], cx);
        });
        cx.run_until_parked();
        mission.read_with(cx, |mission, _| {
            let status = mission.details().unwrap().mission.status;
            assert_eq!(status, MissionStatus::Active);
            assert!(!mission.is_acting() && mission.error().is_none());
        });
    }

    #[gpui::test]
    fn failed_action_is_reported_until_the_next_one(cx: &mut TestAppContext) {
        let mission = open(&Arc::new(Demo::new()), 4, cx);
        mission.update(cx, |mission, cx| mission.act(vec![Action::Submit], cx));
        cx.run_until_parked();
        // Refreshing must not hide it.
        cx.background_executor.advance_clock(REFRESH);
        cx.run_until_parked();
        mission.read_with(cx, |mission, _| assert!(mission.error().is_some()));

        mission.update(cx, |mission, cx| mission.act(vec![Action::Resume], cx));
        cx.run_until_parked();
        mission.read_with(cx, |mission, _| assert!(mission.error().is_none()));
    }

    #[gpui::test]
    fn action_survives_closing(cx: &mut TestAppContext) {
        let demo = Arc::new(Demo::new());
        let mission = open(&demo, 4, cx);
        mission.update(cx, |mission, cx| mission.act(vec![Action::Resume], cx));
        drop(mission);
        cx.run_until_parked();
        let status = demo.missions().unwrap()[4].status;
        assert_eq!(status, MissionStatus::Active);
    }
}
