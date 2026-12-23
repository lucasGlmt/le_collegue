//! Runs agents without HTTP.

mod common;

use std::sync::Arc;
use std::time::Duration;

use api::{Action, MissionView, Supervisor, SupervisorError};
use common::{Database, eventually, send_ask_complete, sleep};
use engine::{EngineError, Event, MissionError, MissionStatus, State};
use uuid::Uuid;

/// Creates a mission and activates it.
fn activate(supervisor: &Supervisor) -> Uuid {
    let ada = supervisor.create_colleague("Ada").unwrap();
    let mission = supervisor.create_mission(ada.id(), "Test").unwrap();
    let id = mission.overview.mission.id();
    supervisor.act(id, Action::Submit).unwrap();
    supervisor.act(id, Action::Activate).unwrap();
    id
}

/// Waits for the mission to be in a state.
#[track_caller]
fn wait_for(supervisor: &Supervisor, id: Uuid, accepts: fn(&State) -> bool) -> MissionView {
    eventually(|| {
        let mission = supervisor.mission(id).unwrap();
        accepts(&mission.overview.state).then_some(mission)
    })
}

fn is_sleeping(state: &State) -> bool {
    matches!(state, State::Sleeping { .. })
}

fn is_awaiting_approval(state: &State) -> bool {
    matches!(state, State::AwaitingApproval { .. })
}

fn is_awaiting_answer(state: &State) -> bool {
    matches!(state, State::AwaitingAnswer { .. })
}

fn is_over(state: &State) -> bool {
    matches!(state, State::Inactive(status) if status.is_terminal())
}

#[test]
fn mission_is_a_draft_until_it_is_activated() {
    let database = Database::new();
    let supervisor = database.start(sleep);
    let ada = supervisor.create_colleague("Ada").unwrap();
    let mission = supervisor.create_mission(ada.id(), "Test").unwrap();
    assert_eq!(
        mission.overview.state,
        State::Inactive(MissionStatus::Draft)
    );
    assert!(mission.running);

    let id = mission.overview.mission.id();
    assert!(matches!(
        supervisor.act(id, Action::Activate),
        Err(SupervisorError::Mission(
            MissionError::InvalidTransition { .. }
        ))
    ));
    supervisor.act(id, Action::Submit).unwrap();
    supervisor.act(id, Action::Activate).unwrap();
    wait_for(&supervisor, id, is_sleeping);
}

#[test]
fn human_replies_until_the_mission_is_over() {
    let database = Database::new();
    let supervisor = database.start(send_ask_complete);
    let id = activate(&supervisor);

    let request = wait_for(&supervisor, id, is_awaiting_approval)
        .pending_request()
        .unwrap();
    supervisor.act(id, Action::Approve { request }).unwrap();

    let request = wait_for(&supervisor, id, is_awaiting_answer)
        .pending_request()
        .unwrap();
    let answer = Action::Answer {
        request,
        answer: "No".into(),
    };
    supervisor.act(id, answer).unwrap();

    let mission = wait_for(&supervisor, id, is_over);
    assert!(!mission.running);
    let journal = supervisor.journal(id, 0, 100).unwrap();
    assert!(journal.iter().any(|entry| matches!(
        &entry.event,
        Event::SkillSucceeded { output, .. } if output == "hello"
    )));
    assert!(matches!(
        supervisor.act(id, Action::Pause),
        Err(SupervisorError::MissionOver(MissionStatus::Completed))
    ));
}

#[test]
fn reply_to_another_request_does_nothing() {
    let database = Database::new();
    let supervisor = database.start(send_ask_complete);
    let id = activate(&supervisor);
    let mission = wait_for(&supervisor, id, is_awaiting_approval);
    let request = mission.pending_request().unwrap();

    assert!(matches!(
        supervisor.act(
            id,
            Action::Approve {
                request: request + 1
            }
        ),
        Err(SupervisorError::OutdatedRequest(_))
    ));
    let answer = Action::Answer {
        request,
        answer: "Yes".into(),
    };
    assert!(matches!(
        supervisor.act(id, answer),
        Err(SupervisorError::Engine(EngineError::NoPendingQuestion))
    ));
    assert_eq!(supervisor.mission(id).unwrap(), mission);
}

#[test]
fn sleeping_agent_can_be_paused_resumed_and_cancelled() {
    let database = Database::new();
    let supervisor = database.start(sleep);
    let id = activate(&supervisor);
    wait_for(&supervisor, id, is_sleeping);

    let mission = supervisor.act(id, Action::Pause).unwrap();
    assert_eq!(
        mission.overview.state,
        State::Inactive(MissionStatus::Paused)
    );
    let mission = supervisor.act(id, Action::Resume).unwrap();
    assert!(is_sleeping(&mission.overview.state));
    let mission = supervisor.act(id, Action::Cancel).unwrap();
    assert!(is_over(&mission.overview.state));
    assert!(!mission.running);
}

#[test]
fn busy_agent_can_be_paused() {
    let database = Database::new();
    // Never sleeps by itself.
    let supervisor = database.start(|_| {
        std::thread::sleep(Duration::from_millis(50));
        engine::Decision::UseSkill {
            skill: "missing".into(),
            input: String::new(),
        }
    });
    let id = activate(&supervisor);

    // Ten steps are allowed in a row: this must not wait for them all.
    supervisor.act(id, Action::Pause).unwrap();
    assert!(supervisor.mission(id).unwrap().overview.journal_len < 5);
}

#[test]
fn missions_resume_after_a_restart() {
    let database = Database::new();
    let supervisor = database.start(send_ask_complete);
    let id = activate(&supervisor);
    let waiting = wait_for(&supervisor, id, is_awaiting_approval);
    assert!(supervisor.stop(Duration::from_secs(5)));
    assert!(!supervisor.mission(id).unwrap().running);
    drop(supervisor);

    let supervisor = database.start(send_ask_complete);
    assert_eq!(supervisor.mission(id).unwrap(), waiting);
    let request = waiting.pending_request().unwrap();
    let deny = Action::Deny {
        request,
        reason: "no".into(),
    };
    supervisor.act(id, deny).unwrap();
    wait_for(&supervisor, id, is_awaiting_answer);
}

#[test]
fn agent_that_cannot_be_saved_stops() {
    let database = Database::new();
    let supervisor = database.start(sleep);
    let id = activate(&supervisor);
    wait_for(&supervisor, id, is_sleeping);

    // Someone else runs the same mission.
    let mut store = database.store();
    let snapshot = store.load(id).unwrap().unwrap();
    let mut journal = snapshot.journal().to_vec();
    journal.extend(snapshot.journal().to_vec());
    store
        .save(&engine::Snapshot::new(
            snapshot.mission().clone(),
            snapshot.state().clone(),
            journal,
        ))
        .unwrap();

    for _ in 0..2 {
        assert!(matches!(
            supervisor.act(id, Action::Pause),
            Err(SupervisorError::AgentStopped)
        ));
    }
    eventually(|| (!supervisor.mission(id).unwrap().running).then_some(()));
}

#[test]
fn invalid_missions_are_not_created() {
    let database = Database::new();
    let supervisor = database.start(sleep);
    let ada = supervisor.create_colleague("Ada").unwrap();

    assert!(matches!(
        supervisor.create_mission(Uuid::nil(), "Test"),
        Err(SupervisorError::UnknownColleague(_))
    ));
    assert!(matches!(
        supervisor.create_mission(ada.id(), " "),
        Err(SupervisorError::Mission(MissionError::BlankObjective))
    ));
    assert!(supervisor.missions().unwrap().is_empty());
    assert!(matches!(
        supervisor.act(Uuid::nil(), Action::Submit),
        Err(SupervisorError::UnknownMission(_))
    ));
}

#[test]
fn agents_run_at_the_same_time() {
    let database = Database::new();
    let supervisor = database.start(sleep);
    let ids: Vec<_> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let supervisor = Arc::clone(&supervisor);
                scope.spawn(move || activate(&supervisor))
            })
            .collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });

    for id in ids {
        wait_for(&supervisor, id, is_sleeping);
    }
    assert_eq!(supervisor.missions().unwrap().len(), 8);
}

/// Writes a note, then sleeps.
fn note_then_sleep(context: &engine::Context<'_>) -> engine::Decision {
    match context.journal.len() {
        0 => engine::Decision::SaveNote {
            title: "seen".into(),
            text: "x".into(),
        },
        _ => sleep(context),
    }
}

#[test]
fn notes_are_kept_after_a_restart() {
    let database = Database::new();
    let supervisor = database.start(note_then_sleep);
    let id = activate(&supervisor);
    wait_for(&supervisor, id, is_sleeping);
    let note = Action::SaveNote {
        title: "tone".into(),
        text: "polite".into(),
    };
    supervisor.act(id, note).unwrap();
    let notes = supervisor.notes(id).unwrap();
    let titles: Vec<_> = notes.iter().map(|(title, _)| title).collect();
    assert_eq!(titles, ["seen", "tone"]);
    assert!(supervisor.stop(Duration::from_secs(5)));

    let supervisor = database.start(note_then_sleep);
    // Saved again from what was restored.
    supervisor.act(id, Action::Pause).unwrap();
    assert_eq!(supervisor.notes(id).unwrap(), notes);
}
