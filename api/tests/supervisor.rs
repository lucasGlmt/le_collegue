//! Runs agents without HTTP.

mod common;

use std::sync::Arc;
use std::time::Duration;

use api::{Action, MissionView, Supervisor, SupervisorError};
use common::{Database, eventually, send_ask_complete, sleep};
use engine::{Channel, Context, Decision, EngineError, Event, MissionError, MissionStatus, State};
use protocol::Update;
use uuid::Uuid;

/// Creates a mission and activates it.
fn activate(supervisor: &Supervisor) -> Uuid {
    let ada = supervisor.create_colleague("Ada").unwrap();
    let mission = supervisor
        .create_mission(ada.colleague.id(), "Test")
        .unwrap();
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
    let mission = supervisor
        .create_mission(ada.colleague.id(), "Test")
        .unwrap();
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
        supervisor.create_mission(ada.colleague.id(), " "),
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

#[test]
fn request_can_be_approved_after_a_message() {
    let database = Database::new();
    let supervisor = database.start(send_ask_complete);
    let id = activate(&supervisor);
    let request = wait_for(&supervisor, id, is_awaiting_approval).pending_request();

    let say = Action::Say {
        text: "Hi".into(),
        channel: Channel::Private,
    };
    let mission = supervisor.act(id, say).unwrap();
    assert!(is_awaiting_approval(&mission.overview.state));
    assert_eq!(mission.pending_request(), request);

    let request = request.unwrap();
    supervisor.act(id, Action::Approve { request }).unwrap();
    wait_for(&supervisor, id, is_awaiting_answer);
}

/// Repeats in the same channel the last message it got, then waits.
fn echo(context: &Context<'_>) -> Decision {
    match context.journal.last().map(|entry| &entry.event) {
        Some(Event::HumanSaid { text, channel }) => Decision::Say {
            text: text.clone(),
            channel: *channel,
        },
        _ => Decision::Wait,
    }
}

fn is_idle(state: &State) -> bool {
    matches!(state, State::Idle)
}

#[test]
fn colleague_has_a_conversation_that_survives_a_restart() {
    let database = Database::new();
    let supervisor = database.start(echo);
    let ada = supervisor.create_colleague("Ada").unwrap();
    let id = ada.conversation.overview.mission.id();
    // It costs nothing until one writes.
    assert!(is_idle(&ada.conversation.overview.state));
    assert_eq!(ada.conversation.overview.journal_len, 0);
    assert!(supervisor.missions().unwrap().is_empty());

    let say = Action::Say {
        text: "Hi".into(),
        channel: Channel::Private,
    };
    supervisor.act(id, say).unwrap();
    wait_for(&supervisor, id, is_idle);
    assert!(supervisor.act(id, Action::Cancel).is_err());
    assert!(supervisor.general(10).unwrap().is_empty());
    assert!(supervisor.stop(Duration::from_secs(5)));
    drop(supervisor);

    let colleagues = database.start(echo).colleagues().unwrap();
    assert_eq!(colleagues.len(), 1);
    assert_eq!(colleagues[0].conversation.overview.mission.id(), id);
    assert_eq!(colleagues[0].conversation.overview.journal_len, 3);
}

#[test]
fn colleague_of_a_previous_version_gets_a_conversation() {
    let database = Database::new();
    let ada = engine::Colleague::new("Ada").unwrap();
    database.store().save_colleague(&ada).unwrap();
    let colleagues = database.start(echo).colleagues().unwrap();
    assert_eq!(colleagues[0].colleague, ada);
    assert!(colleagues[0].conversation.running);
}

#[test]
fn announcement_reaches_all_active_colleagues_or_those_named() {
    let database = Database::new();
    let supervisor = database.start(echo);
    let [ada, bob, eve] =
        ["Ada", "Bob", "Eve"].map(|name| supervisor.create_colleague(name).unwrap());
    let id = |view: &api::ColleagueView| view.colleague.id();
    let conversation = eve.conversation.overview.mission.id();
    supervisor.act(conversation, Action::Pause).unwrap();

    let (message, recipients) = supervisor.announce("Hello").unwrap();
    assert_eq!(message.author, None);
    assert_eq!(recipients, [id(&ada), id(&bob)]);
    eventually(|| (supervisor.general(10).unwrap().len() == 3).then_some(()));

    let (_, recipients) = supervisor.announce("News, @bob?").unwrap();
    assert_eq!(recipients, [id(&bob)]);
    let messages = eventually(|| {
        let messages = supervisor.general(10).unwrap();
        (messages.len() == 5).then_some(messages)
    });
    assert_eq!(messages[0], message);
    let mut authors = [messages[1].author, messages[2].author];
    authors.sort();
    let mut expected = [Some(id(&ada)), Some(id(&bob))];
    expected.sort();
    assert_eq!(authors, expected);
    assert_eq!(messages[4].author, Some(id(&bob)));

    assert!(supervisor.announce(" ").is_err());
    assert_eq!(supervisor.general(10).unwrap().len(), 5);
}

#[test]
fn changes_are_published_until_the_end() {
    let database = Database::new();
    let supervisor = database.start(echo);
    let ada = supervisor.create_colleague("Ada").unwrap();
    let id = ada.conversation.overview.mission.id();
    let mut updates = supervisor.subscribe().unwrap();

    supervisor.announce("Hello").unwrap();
    wait_for(&supervisor, id, is_idle);
    assert!(supervisor.stop(Duration::from_secs(5)));

    // This ends because subscriptions do, once agents are stopped.
    let received: Vec<_> = std::iter::from_fn(|| updates.blocking_recv().ok()).collect();
    let mission = Update::Mission { id };
    assert_eq!(
        received,
        [
            // The message is saved, received, replied to, then the agent waits.
            Update::General,
            mission,
            mission,
            Update::General,
            mission,
        ]
    );
    assert!(supervisor.subscribe().is_none());
}

#[test]
fn replies_are_unread_until_marked() {
    let database = Database::new();
    let supervisor = database.start(echo);
    let ada = supervisor.create_colleague("Ada").unwrap();
    let id = ada.colleague.id();
    let conversation = ada.conversation.overview.mission.id();
    let say = Action::Say {
        text: "Hi".into(),
        channel: Channel::Private,
    };
    supervisor.act(conversation, say).unwrap();
    supervisor.announce("Hello").unwrap();
    let unread = || {
        (
            supervisor.colleagues().unwrap()[0].unread,
            supervisor.general_unread().unwrap(),
        )
    };
    eventually(|| (unread() == (1, 1)).then_some(()));

    // Only what is already written can be read.
    let later = std::time::SystemTime::now() + Duration::from_secs(3600);
    assert_eq!(supervisor.mark_read(id, later).unwrap().unread, 0);
    assert_eq!(unread(), (0, 1));
    assert_eq!(supervisor.mark_general_read(later).unwrap(), 0);
    supervisor.announce("Hello").unwrap();
    eventually(|| (unread() == (0, 1)).then_some(()));

    assert!(supervisor.mark_read(Uuid::new_v4(), later).is_err());
}

fn is_unassigned(state: &State) -> bool {
    matches!(state, State::Unassigned)
}

#[test]
fn mission_goes_from_a_colleague_to_another() {
    let database = Database::new();
    let supervisor = database.start(send_ask_complete);
    let id = activate(&supervisor);
    let request = wait_for(&supervisor, id, is_awaiting_approval)
        .pending_request()
        .unwrap();

    let mission = supervisor.assign(id, None).unwrap();
    assert_eq!(mission.overview.mission.colleague_id(), None);
    assert!(is_unassigned(&mission.overview.state));
    // Nobody would run it.
    assert!(matches!(
        supervisor.act(id, Action::Approve { request }),
        Err(SupervisorError::Engine(EngineError::NoPendingApproval))
    ));
    supervisor.stop(Duration::from_secs(5));
    let supervisor = database.start(send_ask_complete);
    assert!(is_unassigned(
        &supervisor.mission(id).unwrap().overview.state
    ));

    let bob = supervisor.create_colleague("Bob").unwrap().colleague.id();
    supervisor.assign(id, Some(bob)).unwrap();
    let mission = wait_for(&supervisor, id, is_awaiting_approval);
    assert_eq!(mission.overview.mission.colleague_id(), Some(bob));
    // The previous request can't be approved by mistake.
    assert_ne!(mission.pending_request(), Some(request));
    let journal = supervisor.journal(id, 0, 100).unwrap();
    let given = Event::Assigned {
        colleague: "Bob".into(),
    };
    let events: Vec<_> = journal.iter().map(|entry| &entry.event).collect();
    assert_eq!(events[1..3], [&Event::Unassigned, &given]);
    // Nothing changes.
    let same = supervisor.assign(id, Some(bob)).unwrap();
    assert_eq!(same, mission);

    assert!(matches!(
        supervisor.assign(id, Some(Uuid::new_v4())),
        Err(SupervisorError::UnknownColleague(_))
    ));
    let conversation = supervisor.colleagues().unwrap()[0].conversation.clone();
    assert!(matches!(
        supervisor.assign(conversation.overview.mission.id(), None),
        Err(SupervisorError::Mission(MissionError::Endless { .. }))
    ));
    supervisor.act(id, Action::Cancel).unwrap();
    assert!(matches!(
        supervisor.assign(id, None),
        Err(SupervisorError::MissionOver(MissionStatus::Cancelled))
    ));
}

#[test]
fn missions_of_a_deleted_colleague_wait_for_another() {
    let database = Database::new();
    let supervisor = database.start(sleep);
    let id = activate(&supervisor);
    wait_for(&supervisor, id, is_sleeping);
    let ada = supervisor.colleagues().unwrap()[0].clone();
    let over = supervisor
        .create_mission(ada.colleague.id(), "Over")
        .unwrap();
    let over = over.overview.mission.id();
    supervisor.act(over, Action::Cancel).unwrap();
    let mut updates = supervisor.subscribe().unwrap();

    supervisor.delete_colleague(ada.colleague.id()).unwrap();
    assert!(supervisor.colleagues().unwrap().is_empty());
    let conversation = ada.conversation.overview.mission.id();
    assert!(matches!(
        supervisor.mission(conversation),
        Err(SupervisorError::UnknownMission(_))
    ));
    let mission = supervisor.mission(id).unwrap();
    assert!(is_unassigned(&mission.overview.state));
    assert!(mission.running);
    let over = supervisor.mission(over).unwrap().overview.mission;
    assert_eq!(over.colleague_id(), None);
    assert!(std::iter::from_fn(|| updates.try_recv().ok()).any(|u| u == Update::Everything));
    assert!(matches!(
        supervisor.delete_colleague(ada.colleague.id()),
        Err(SupervisorError::UnknownColleague(_))
    ));

    let bob = supervisor.create_colleague("Bob").unwrap().colleague.id();
    supervisor.assign(id, Some(bob)).unwrap();
    wait_for(&supervisor, id, is_sleeping);
    supervisor.stop(Duration::from_secs(5));
    let supervisor = database.start(sleep);
    assert_eq!(supervisor.colleagues().unwrap().len(), 1);
}
