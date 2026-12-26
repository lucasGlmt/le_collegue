//! Runs agents without HTTP.

mod common;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use api::{Action, AgentFactory, ColleagueView, Meter, MissionView, Supervisor, SupervisorError};
use common::{COST, Database, eventually, send_ask_complete, sleep};
use engine::review::{Dossier, Finding, ReviewDecision};
use engine::{
    BoxError, Brain, Channel, Context, Decision, EngineError, Entry, Event, Mission, MissionError,
    MissionStatus, News, Report, Skill, State, Watch, project::Action as ProjectAction,
};
use protocol::{Cap, Leave, Model, PluginStatus, Text, Update};
use skills::files::Workspace;
use store::Expense;
use uuid::Uuid;

/// Creates a mission and activates it.
fn activate(supervisor: &Supervisor) -> Uuid {
    let ada = supervisor.create_colleague("Ada", "", None).unwrap();
    let mission = supervisor
        .create_mission(ada.colleague.id(), "Test", None)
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
    let ada = supervisor.create_colleague("Ada", "", None).unwrap();
    let mission = supervisor
        .create_mission(ada.colleague.id(), "Test", None)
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
    let ada = supervisor.create_colleague("Ada", "", None).unwrap();

    assert!(matches!(
        supervisor.create_mission(Uuid::nil(), "Test", None),
        Err(SupervisorError::UnknownColleague(_))
    ));
    assert!(matches!(
        supervisor.create_mission(ada.colleague.id(), " ", None),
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

fn is_idle_or_sleeping(state: &State) -> bool {
    is_idle(state) || is_sleeping(state)
}

fn is_idle(state: &State) -> bool {
    matches!(state, State::Idle)
}

#[test]
fn colleague_has_a_conversation_that_survives_a_restart() {
    let database = Database::new();
    let supervisor = database.start(echo);
    let ada = supervisor.create_colleague("Ada", "", None).unwrap();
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
        ["Ada", "Bob", "Eve"].map(|name| supervisor.create_colleague(name, "", None).unwrap());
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
    let ada = supervisor.create_colleague("Ada", "", None).unwrap();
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
    let ada = supervisor.create_colleague("Ada", "", None).unwrap();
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

    let bob = supervisor
        .create_colleague("Bob", "", None)
        .unwrap()
        .colleague
        .id();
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
        .create_mission(ada.colleague.id(), "Over", None)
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

    let bob = supervisor
        .create_colleague("Bob", "", None)
        .unwrap()
        .colleague
        .id();
    supervisor.assign(id, Some(bob)).unwrap();
    wait_for(&supervisor, id, is_sleeping);
    supervisor.stop(Duration::from_secs(5));
    let supervisor = database.start(sleep);
    assert_eq!(supervisor.colleagues().unwrap().len(), 1);
}

/// Says who it is, then waits for a message.
fn present_itself(context: &Context<'_>) -> Decision {
    match (
        context.journal.last().map(|entry| &entry.event),
        context.colleague,
    ) {
        (Some(Event::HumanSaid { .. }), Some(colleague)) => Decision::Say {
            text: format!("{}: {}", colleague.name(), colleague.instructions()),
            channel: Channel::Private,
        },
        _ => Decision::Wait,
    }
}

#[test]
fn colleague_follows_its_instructions_everywhere() {
    let database = Database::new();
    let supervisor = database.start(present_itself);
    let ada = supervisor
        .create_colleague("Ada", "Be brief", None)
        .unwrap();
    let bob = supervisor.create_colleague("Bob", "", None).unwrap();
    let ada_id = ada.colleague.id();
    let talk = ada.conversation.overview.mission.id();
    let mission = supervisor.create_mission(ada_id, "Test", None).unwrap();
    let mission = mission.overview.mission.id();
    supervisor.act(mission, Action::Submit).unwrap();
    supervisor.act(mission, Action::Activate).unwrap();
    let ask = |supervisor: &Supervisor, id| {
        let from = supervisor.mission(id).unwrap().overview.journal_len;
        let say = Action::Say {
            text: "Who are you?".into(),
            channel: Channel::Private,
        };
        supervisor.act(id, say).unwrap();
        eventually(|| {
            let journal = supervisor.journal(id, from, 100).unwrap();
            journal.into_iter().find_map(|entry| match entry.event {
                Event::AgentSaid { text, .. } => Some(text),
                _ => None,
            })
        })
    };
    assert_eq!(ask(&supervisor, talk), "Ada: Be brief");
    assert_eq!(ask(&supervisor, mission), "Ada: Be brief");

    let view = supervisor.instruct(ada_id, "Be formal").unwrap();
    assert_eq!(view.colleague.instructions(), "Be formal");
    assert_eq!(ask(&supervisor, talk), "Ada: Be formal");
    assert_eq!(ask(&supervisor, mission), "Ada: Be formal");
    supervisor
        .assign(mission, Some(bob.colleague.id()))
        .unwrap();
    assert_eq!(ask(&supervisor, mission), "Bob: ");

    supervisor.stop(Duration::from_secs(5));
    let supervisor = database.start(present_itself);
    assert_eq!(ask(&supervisor, talk), "Ada: Be formal");
}

/// Runs the only mission when the human writes, and does it when requested.
fn delegate(context: &Context<'_>) -> Decision {
    let last = context.journal.last().map(|entry| &entry.event);
    match (last, context.missions) {
        (Some(Event::HumanSaid { text, .. }), [mission]) => Decision::UseSkill {
            skill: "run_mission".into(),
            input: format!("{}\n{text}", mission.id),
        },
        (Some(Event::Requested { text }), _) => Decision::Say {
            text: format!("Done: {text}"),
            channel: Channel::Private,
        },
        _ if context.mission.is_conversation() => Decision::Wait,
        _ => sleep(context),
    }
}

#[test]
fn mission_is_run_from_the_conversation_and_reports_there() {
    let database = Database::new();
    let supervisor = database.start(delegate);
    let ada = supervisor.create_colleague("Ada", "", None).unwrap();
    let bob = supervisor.create_colleague("Bob", "", None).unwrap();
    let talk = ada.conversation.overview.mission.id();
    let start = |colleague| {
        let mission = supervisor.create_mission(colleague, "Watch", None).unwrap();
        let id = mission.overview.mission.id();
        supervisor.act(id, Action::Submit).unwrap();
        supervisor.act(id, Action::Activate).unwrap();
        wait_for(&supervisor, id, is_sleeping);
        id
    };
    let mission = start(ada.colleague.id());
    // Ada must not see it.
    let other = start(bob.colleague.id());

    let events = |id| -> Vec<Event> {
        let journal = supervisor.journal(id, 0, 100).unwrap();
        journal.into_iter().map(|entry| entry.event).collect()
    };
    let ask = |text: &str| {
        let say = Action::Say {
            text: text.into(),
            channel: Channel::Private,
        };
        supervisor.act(talk, say).unwrap();
    };
    ask("Now!");
    let expected = Event::MissionReported {
        mission,
        objective: "Watch".into(),
        report: Report::Said {
            text: "Done: Now!".into(),
        },
    };
    eventually(|| events(talk).contains(&expected).then_some(()));
    let requested = Event::Requested {
        text: "Now!".into(),
    };
    assert!(events(mission).contains(&requested));
    assert!(!events(other).contains(&requested));
    let unread = |index: usize| supervisor.colleagues().unwrap()[index].unread;
    assert_eq!((unread(0), unread(1)), (1, 0));

    supervisor.act(mission, Action::Pause).unwrap();
    ask("Again");
    eventually(|| {
        let refused = |event: &Event| matches!(event, Event::SkillFailed { error, .. } if error.contains("paused"));
        events(talk).iter().any(refused).then_some(())
    });
}

#[test]
fn conversation_shows_what_a_mission_waits_for() {
    let database = Database::new();
    let supervisor = database.start(|context| match context.mission.is_conversation() {
        true => Decision::Wait,
        false => send_ask_complete(context),
    });
    let id = activate(&supervisor);
    let request = |view: MissionView| view.pending_request().unwrap();
    let view = wait_for(&supervisor, id, is_awaiting_approval);
    supervisor
        .act(
            id,
            Action::Approve {
                request: request(view),
            },
        )
        .unwrap();
    let view = wait_for(&supervisor, id, is_awaiting_answer);
    let answer = Action::Answer {
        request: request(view),
        answer: "No".into(),
    };
    supervisor.act(id, answer).unwrap();
    let talk = supervisor.colleagues().unwrap()[0]
        .conversation
        .overview
        .mission
        .id();
    let reports = eventually(|| {
        let journal = supervisor.journal(talk, 0, 100).unwrap();
        let reports: Vec<_> = journal
            .into_iter()
            .filter_map(|entry| match entry.event {
                Event::MissionReported { report, .. } => Some(report),
                _ => None,
            })
            .collect();
        (reports.len() == 3).then_some(reports)
    });
    let expected = [
        Report::NeedsApproval {
            skill: "send".into(),
        },
        Report::Asked {
            question: "Again?".into(),
        },
        Report::Completed {
            summary: "done".into(),
        },
    ];
    assert_eq!(reports, expected);
}

/// Asks the same thing twice to a mission that takes some time.
fn insist(context: &Context<'_>) -> Decision {
    let last = context.journal.last().map(|entry| &entry.event);
    let pause = || std::thread::sleep(Duration::from_millis(200));
    match (last, context.missions) {
        (Some(Event::HumanSaid { .. } | Event::SkillSucceeded { .. }), [mission]) => {
            pause();
            Decision::UseSkill {
                skill: "run_mission".into(),
                input: mission.id.to_string(),
            }
        }
        (Some(Event::Requested { .. }), _) => {
            pause();
            pause();
            pause();
            sleep(context)
        }
        _ if context.mission.is_conversation() => Decision::Wait,
        _ => sleep(context),
    }
}

#[test]
fn mission_is_not_run_twice_for_the_same_request() {
    let database = Database::new();
    let supervisor = database.start(insist);
    let mission = activate(&supervisor);
    wait_for(&supervisor, mission, is_sleeping);
    let ada = supervisor.colleagues().unwrap().remove(0);
    let talk = ada.conversation.overview.mission.id();
    let say = Action::Say {
        text: "Now!".into(),
        channel: Channel::Private,
    };
    supervisor.act(talk, say).unwrap();
    eventually(|| {
        let journal = supervisor.journal(talk, 0, 100).unwrap();
        let refused = |event: &Event| matches!(event, Event::SkillFailed { error, .. } if error.contains("already"));
        journal.iter().any(|e| refused(&e.event)).then_some(())
    });
    let journal = supervisor.journal(mission, 0, 100).unwrap();
    let requests = journal
        .iter()
        .filter(|e| matches!(e.event, Event::Requested { .. }));
    assert_eq!(requests.count(), 1);
}

/// Uses the skill named by the first line of what the human writes. `ID` stands
/// for the only mission.
fn obey(context: &Context<'_>) -> Decision {
    let last = context.journal.last().map(|entry| &entry.event);
    match last {
        Some(Event::HumanSaid { text, .. }) => {
            let (skill, input) = text.split_once('\n').unwrap();
            let id = context.missions.first().map(|mission| mission.id);
            Decision::UseSkill {
                skill: skill.into(),
                input: input.replace("ID", &id.unwrap_or_default().to_string()),
            }
        }
        _ if context.mission.is_conversation() => Decision::Wait,
        _ => sleep(context),
    }
}

/// Writes to the agent, and waits until it has nothing left to do.
fn tell(supervisor: &Supervisor, talk: Uuid, text: &str) -> MissionView {
    let say = Action::Say {
        text: text.into(),
        channel: Channel::Private,
    };
    supervisor.act(talk, say).unwrap();
    wait_for(supervisor, talk, |state| *state != State::Ready)
}

fn approve(supervisor: &Supervisor, view: &MissionView) {
    let request = view.pending_request().expect("nothing to approve");
    let id = view.overview.mission.id();
    supervisor.act(id, Action::Approve { request }).unwrap();
    wait_for(supervisor, id, |state| *state == State::Idle);
}

fn last_error(supervisor: &Supervisor, id: Uuid) -> Option<String> {
    let journal = supervisor.journal(id, 0, 100).unwrap();
    journal
        .into_iter()
        .rev()
        .find_map(|entry| match entry.event {
            Event::SkillFailed { error, .. } => Some(error),
            _ => None,
        })
}

#[test]
fn missions_are_managed_from_the_conversation() {
    let database = Database::new();
    let supervisor = database.start(obey);
    let ada = supervisor.create_colleague("Ada", "", None).unwrap();
    let talk = ada.conversation.overview.mission.id();

    let view = tell(&supervisor, talk, "create_mission\nRead the news");
    assert!(supervisor.missions().unwrap().is_empty());
    approve(&supervisor, &view);
    let created = supervisor.missions().unwrap().remove(0).overview.mission;
    assert_eq!(created.objective(), "Read the news");
    assert_eq!(created.colleague_id(), Some(ada.colleague.id()));
    let id = created.id();
    wait_for(&supervisor, id, is_sleeping);

    // Nobody is asked to approve what can't be done.
    for (order, expected) in [
        ("create_mission\nRead the news", "already have"),
        ("create_mission\n ", "between 1 and"),
        ("change_mission\nID", "between 1 and"),
        ("change_mission\nThe news\nTest", "must be the id"),
        ("resume_mission\nID", "already in progress"),
    ] {
        let view = tell(&supervisor, talk, order);
        assert_eq!(view.pending_request(), None, "{order}");
        let error = last_error(&supervisor, talk).unwrap();
        assert!(error.contains(expected), "{order}: {error}");
    }

    let view = tell(
        &supervisor,
        talk,
        "change_mission\nID\nRead the mails\nTwice",
    );
    approve(&supervisor, &view);
    wait_for(&supervisor, id, is_sleeping);
    let redefined = Event::Redefined {
        objective: "Read the mails\nTwice".into(),
    };
    let journal = supervisor.journal(id, 0, 100).unwrap();
    assert!(journal.iter().any(|entry| entry.event == redefined));

    let status = || supervisor.mission(id).unwrap().overview.mission.status();
    let view = tell(&supervisor, talk, "pause_mission\nID");
    assert_eq!(view.pending_request(), None);
    assert_eq!(status(), MissionStatus::Paused);
    let view = tell(&supervisor, talk, "resume_mission\nID");
    assert_eq!(status(), MissionStatus::Paused);
    approve(&supervisor, &view);
    assert_eq!(status(), MissionStatus::Active);

    // All this is saved.
    supervisor.stop(Duration::from_secs(5));
    let supervisor = database.start(obey);
    let mission = supervisor.mission(id).unwrap().overview.mission;
    assert_eq!(mission.objective(), "Read the mails\nTwice");
    let view = tell(&supervisor, talk, "cancel_mission\nID");
    approve(&supervisor, &view);
    let mission = supervisor.mission(id).unwrap().overview.mission;
    assert_eq!(mission.status(), MissionStatus::Cancelled);
}

#[test]
fn missions_of_others_are_out_of_reach() {
    let database = Database::new();
    let supervisor = database.start(obey);
    let ada = supervisor.create_colleague("Ada", "", None).unwrap();
    let bob = supervisor.create_colleague("Bob", "", None).unwrap();
    let mission = supervisor
        .create_mission(bob.colleague.id(), "Test", None)
        .unwrap();
    let id = mission.overview.mission.id();
    let talk = ada.conversation.overview.mission.id();
    let view = tell(&supervisor, talk, &format!("cancel_mission\n{id}"));
    assert_eq!(view.pending_request(), None);
    let error = last_error(&supervisor, talk).unwrap();
    assert!(error.contains("no such mission"), "{error}");
}

#[test]
fn colleague_is_deleted_while_it_creates_a_mission() {
    let database = Database::new();
    let supervisor = database.start(obey);
    for round in 0..10 {
        let ada = supervisor.create_colleague("Ada", "", None).unwrap();
        let talk = ada.conversation.overview.mission.id();
        let view = tell(&supervisor, talk, &format!("create_mission\nTest {round}"));
        let request = view.pending_request().unwrap();
        std::thread::scope(|scope| {
            // Whoever is first, none must wait for the other forever.
            scope.spawn(|| supervisor.act(talk, Action::Approve { request }));
            supervisor.delete_colleague(ada.colleague.id()).unwrap();
        });
    }
    let missions = supervisor.missions().unwrap();
    let is_orphan = |view: &MissionView| view.overview.mission.colleague_id().is_none();
    assert!(missions.iter().all(is_orphan));
}

/// Notes what the human writes. A mission says what it knows when requested.
fn remember(context: &Context<'_>) -> Decision {
    let last = context.journal.last().map(|entry| &entry.event);
    let known = || context.shared.iter().map(|(_, note)| note.text.as_str());
    match last {
        Some(Event::HumanSaid { text, .. }) if context.mission.is_conversation() => {
            Decision::SaveNote {
                title: "Style".into(),
                text: text.clone(),
            }
        }
        Some(Event::HumanSaid { .. }) => Decision::Say {
            text: format!("I know: {}", known().collect::<Vec<_>>().join(", ")),
            channel: Channel::Private,
        },
        _ if context.mission.is_conversation() => Decision::Wait,
        _ => sleep(context),
    }
}

#[test]
fn missions_know_what_their_colleague_was_told() {
    let database = Database::new();
    let supervisor = database.start(remember);
    let mission = activate(&supervisor);
    let ada = supervisor.colleagues().unwrap().remove(0);
    let bob = supervisor.create_colleague("Bob", "", None).unwrap();
    let talk = |view: &api::ColleagueView| view.conversation.overview.mission.id();
    let ask = || {
        let from = supervisor.mission(mission).unwrap().overview.journal_len;
        tell(&supervisor, mission, "What do you know?");
        let journal = supervisor.journal(mission, from, 100).unwrap();
        let said = journal.into_iter().find_map(|entry| match entry.event {
            Event::AgentSaid { text, .. } => Some(text),
            _ => None,
        });
        said.unwrap()
    };
    wait_for(&supervisor, mission, is_sleeping);
    assert_eq!(ask(), "I know: ");
    tell(&supervisor, talk(&ada), "Be brief");
    tell(&supervisor, talk(&bob), "Be formal");
    assert_eq!(ask(), "I know: Be brief");

    // What the human corrects is known at once.
    let note = Action::SaveNote {
        title: "Style".into(),
        text: "Be very brief".into(),
    };
    supervisor.act(talk(&ada), note).unwrap();
    assert_eq!(ask(), "I know: Be very brief");
    let note = Action::DeleteNote {
        title: "Style".into(),
    };
    supervisor.act(talk(&ada), note).unwrap();
    assert_eq!(ask(), "I know: ");

    let bob_id = bob.colleague.id();
    supervisor.assign(mission, Some(bob_id)).unwrap();
    assert_eq!(ask(), "I know: Be formal");
}

/// Its agents write which model they rely on. Those of the list are available, and the last
/// one has no price.
struct Models(&'static [&'static str]);

struct Named(String);

impl Brain for Named {
    fn decide(&mut self, context: &Context<'_>) -> Result<Decision, BoxError> {
        let title = self.0.clone();
        Ok(
            match context.memory.iter().any(|(known, _)| *known == title) {
                true => Decision::SleepUntil(context.now + Duration::from_secs(3600)),
                false => Decision::SaveNote {
                    title,
                    text: "used".into(),
                },
            },
        )
    }
}

impl AgentFactory for Models {
    fn brain(&self, model: Option<&str>, _: Meter) -> Result<Box<dyn Brain>, BoxError> {
        Ok(Box::new(Named(model.unwrap_or("default").into())))
    }

    fn models(&self) -> Vec<protocol::Model> {
        let models = self.0.iter().enumerate();
        models
            .map(|(index, id)| protocol::Model {
                id: (*id).into(),
                provider: "test".into(),
                name: (*id).into(),
                price: (index + 1 < self.0.len()).then_some(PRICE),
                is_default: false,
            })
            .collect()
    }

    fn setup(&self) -> protocol::Setup {
        protocol::Setup {
            price: Some(PRICE),
            ..protocol::Setup::default()
        }
    }

    fn skills(&self, _: &Mission) -> Vec<Box<dyn Skill>> {
        Vec::new()
    }
}

const PRICE: protocol::Price = protocol::Price {
    input: 1,
    output: 1,
};

#[test]
fn models_are_chosen_at_any_time() {
    let database = Database::new();
    let start = |models| Supervisor::start(database.store(), Models(models)).unwrap();
    let supervisor = start(&["a", "b", "unpriced"]);
    let ada = supervisor.create_colleague("Ada", "", None).unwrap();
    let bob = supervisor.create_colleague("Bob", "", Some("b")).unwrap();
    let (ada, talk) = (ada.colleague.id(), ada.conversation.overview.mission.id());
    let bob = bob.colleague.id();
    let mission = supervisor.create_mission(ada, "Test", None).unwrap();
    let mission = mission.overview.mission.id();
    supervisor.act(mission, Action::Submit).unwrap();
    supervisor.act(mission, Action::Activate).unwrap();
    // Wakes it up, and waits until it used this model.
    let uses = |supervisor: &Supervisor, id, model: &str| {
        let say = Action::Say {
            text: "Hi".into(),
            channel: Channel::Private,
        };
        supervisor.act(id, say).unwrap();
        eventually(|| {
            let notes = supervisor.notes(id).unwrap();
            notes.iter().any(|(title, _)| title == model).then_some(())
        });
        let delete = Action::DeleteNote {
            title: model.into(),
        };
        supervisor.act(id, delete).unwrap();
        // It wrote nothing else.
        wait_for(supervisor, id, is_sleeping);
    };
    uses(&supervisor, mission, "default");

    // The conversation changes alone.
    supervisor.set_mission_model(talk, Some("a")).unwrap();
    uses(&supervisor, talk, "a");
    supervisor.set_model(ada, Some("b")).unwrap();
    uses(&supervisor, mission, "b");
    uses(&supervisor, talk, "a");
    supervisor.set_mission_model(talk, None).unwrap();
    uses(&supervisor, talk, "b");
    supervisor.set_mission_model(talk, Some("a")).unwrap();

    // A mission follows its new colleague, unless it has its own model.
    supervisor.set_model(ada, None).unwrap();
    supervisor.assign(mission, Some(bob)).unwrap();
    uses(&supervisor, mission, "b");

    // A limit needs prices.
    let is_unpriced =
        |result: Result<_, SupervisorError>| matches!(result, Err(SupervisorError::UnknownPrice));
    let monthly = Some(1_000_000);
    supervisor.set_cap(ada, Cap { monthly }).unwrap();
    let refused = supervisor.set_mission_model(talk, Some("unpriced"));
    assert!(is_unpriced(refused.map(drop)));
    assert!(is_unpriced(
        supervisor.set_model(ada, Some("unpriced")).map(drop)
    ));
    supervisor
        .set_mission_model(mission, Some("unpriced"))
        .unwrap();
    assert!(is_unpriced(
        supervisor.set_cap(bob, Cap { monthly }).map(drop)
    ));
    assert!(is_unpriced(supervisor.assign(mission, Some(ada)).map(drop)));
    supervisor.set_cap(ada, Cap { monthly: None }).unwrap();
    let budget = |monthly| {
        let alert = None;
        supervisor.set_budget(protocol::Budget { monthly, alert })
    };
    assert!(is_unpriced(budget(monthly).map(drop)));
    supervisor.set_mission_model(mission, None).unwrap();
    budget(monthly).unwrap();
    assert!(is_unpriced(
        supervisor.set_model(bob, Some("unpriced")).map(drop)
    ));
    let refused = supervisor.create_colleague("Eve", "", Some("unpriced"));
    assert!(is_unpriced(refused.map(drop)));
    budget(None).unwrap();

    // Choices are kept, and ignored while they are not available.
    assert!(supervisor.stop(Duration::from_secs(5)));
    drop(supervisor);
    let supervisor = start(&["b", "unpriced"]);
    uses(&supervisor, talk, "default");
    uses(&supervisor, mission, "b");
    assert!(supervisor.stop(Duration::from_secs(5)));
    drop(supervisor);
    uses(&start(&["a", "unpriced"]), talk, "a");
}

#[test]
fn colleagues_do_nothing_while_on_leave() {
    let database = Database::new();
    let supervisor = database.start(sleep);
    let id = activate(&supervisor);
    wait_for(&supervisor, id, is_sleeping);
    let ada = supervisor.colleagues().unwrap()[0].clone();
    let (colleague, talk) = (ada.colleague.id(), ada.conversation.overview.mission.id());
    let requests = |supervisor: &Supervisor| supervisor.administration().unwrap().month.requests;
    let say = |supervisor: &Supervisor, id| {
        let say = Action::Say {
            text: "Any news?".into(),
            channel: Channel::Private,
        };
        supervisor.act(id, say).unwrap()
    };
    let today = jiff::ZonedDateTime::now().date();
    let too_soon = Leave { back: Some(today) };
    let refused = supervisor.set_leave(colleague, Some(too_soon));
    assert!(matches!(refused, Err(SupervisorError::InvalidLeave)));

    let before = requests(&supervisor);
    let leave = Leave { back: None };
    let view = supervisor.set_leave(colleague, Some(leave)).unwrap();
    assert_eq!((view.leave, view.conversation.away), (Some(leave), true));
    for id in [id, talk] {
        let view = say(&supervisor, id);
        assert!(view.away && view.overview.state == State::Ready);
    }
    let (_, heard) = supervisor.announce("Hello").unwrap();
    assert!(heard.is_empty());
    // A new mission waits too.
    let new = supervisor.create_mission(colleague, "Test", None).unwrap();
    let new = new.overview.mission.id();
    supervisor.act(new, Action::Submit).unwrap();
    supervisor.act(new, Action::Activate).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(requests(&supervisor), before);

    // Even after a restart, and until it is back.
    assert!(supervisor.stop(Duration::from_secs(5)));
    drop(supervisor);
    let supervisor = database.start(sleep);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(requests(&supervisor), before);
    // It can still be given up.
    let cancelled = supervisor.act(new, Action::Cancel).unwrap();
    assert!(!cancelled.away);

    let view = supervisor.set_leave(colleague, None).unwrap();
    assert_eq!((view.leave, view.conversation.away), (None, false));
    for id in [id, talk] {
        wait_for(&supervisor, id, is_sleeping);
    }
    assert_eq!(requests(&supervisor), before + 2);
}

#[test]
fn colleagues_share_a_budget() {
    let database = Database::new();
    let supervisor = database.start(sleep);
    let id = activate(&supervisor);
    wait_for(&supervisor, id, is_sleeping);
    let bob = supervisor.create_colleague("Bob", "", None).unwrap();
    let bob = bob.conversation.overview.mission.id();
    let say = |id| {
        let say = Action::Say {
            text: "Hi".into(),
            channel: Channel::Private,
        };
        supervisor.act(id, say).unwrap();
    };
    let requests = || supervisor.administration().unwrap().month.requests;
    let is_reached = || {
        let alert = supervisor.budget_alert().unwrap();
        alert.map(protocol::BudgetAlert::is_reached)
    };
    let limit = |monthly, alert| {
        supervisor
            .set_budget(protocol::Budget { monthly, alert })
            .unwrap()
    };
    assert_eq!((requests(), is_reached()), (1, None));
    limit(Some(2 * COST), Some(60));
    assert_eq!(is_reached(), None);
    limit(Some(2 * COST), Some(50));
    assert_eq!(is_reached(), Some(false));

    // What one spends is no longer there for the other.
    say(bob);
    eventually(|| (is_reached() == Some(true)).then_some(()));
    wait_for(&supervisor, bob, is_sleeping);
    say(id);
    eventually(|| {
        let journal = supervisor.journal(id, 0, 100).unwrap();
        let mut events = journal.into_iter().map(|entry| entry.event);
        events
            .any(|event| matches!(event, Event::OutOfBudget { .. }))
            .then_some(())
    });
    assert_eq!(requests(), 2);

    // It goes on at once.
    limit(None, None);
    eventually(|| (requests() == 3).then_some(()));
    assert_eq!(is_reached(), None);
}

#[test]
fn colleagues_stop_once_they_spent_enough() {
    let database = Database::new();
    let supervisor = database.start(sleep);
    let id = activate(&supervisor);
    wait_for(&supervisor, id, is_sleeping);
    let ada = supervisor.colleagues().unwrap()[0].clone();
    let colleague = ada.colleague.id();
    let limit = |monthly| supervisor.set_cap(colleague, Cap { monthly }).unwrap();
    let wake = |text: &str| {
        let say = Action::Say {
            text: text.into(),
            channel: Channel::Private,
        };
        supervisor.act(id, say).unwrap();
        wait_for(&supervisor, id, is_sleeping);
    };
    let stops = || {
        let journal = supervisor.journal(id, 0, 100).unwrap();
        let is_stop = |event: &Event| matches!(event, Event::OutOfBudget { .. });
        journal.iter().filter(|entry| is_stop(&entry.event)).count()
    };

    limit(Some(2 * COST));
    wake("One more");
    assert_eq!(stops(), 0);
    wake("And another one");
    assert_eq!(stops(), 1);
    let administration = supervisor.administration().unwrap();
    assert_eq!(administration.month.cost, 2 * COST);
    assert_eq!(administration.month.requests, 2);
    assert_eq!(administration.days.len(), 30);
    assert_eq!(administration.days[29].spent, administration.month);
    assert_eq!(administration.colleagues[0].cap, Some(2 * COST));
    assert_eq!(administration.missions[0].mission_id, id);

    // The human is told in the conversation.
    let conversation = ada.conversation.overview.mission.id();
    eventually(|| {
        let journal = supervisor.journal(conversation, 0, 100).unwrap();
        let mut events = journal.into_iter().map(|entry| entry.event);
        events.find(|event| {
            matches!(
                event,
                Event::MissionReported {
                    report: Report::OutOfBudget { .. },
                    ..
                }
            )
        })
    });

    // It reads what was said meanwhile as soon as it can.
    limit(None);
    eventually(|| {
        let month = supervisor.administration().unwrap().month;
        (month.requests == 3).then_some(())
    });

    // What was spent is still counted.
    supervisor.delete_colleague(colleague).unwrap();
    let administration = supervisor.administration().unwrap();
    assert_eq!(administration.month.cost, 3 * COST);
    assert_eq!(administration.colleagues[0].colleague_id, None);
}

#[test]
fn trusted_sites_are_given_to_agents_even_after_a_restart() {
    #[derive(Clone, Default)]
    struct Sites(Arc<Mutex<Vec<String>>>);

    impl AgentFactory for Sites {
        fn brain(&self, _: Option<&str>, _: Meter) -> Result<Box<dyn Brain>, BoxError> {
            Err("not needed".into())
        }

        fn skills(&self, _: &Mission) -> Vec<Box<dyn Skill>> {
            Vec::new()
        }

        fn trust(&self, sites: Vec<String>) {
            *self.0.lock().unwrap() = sites;
        }
    }

    let database = Database::new();
    let factory = Sites::default();
    let supervisor = Supervisor::start(database.store(), factory.clone()).unwrap();
    supervisor.trust_site("Flutter.dev").unwrap();
    supervisor.trust_site("rust-lang.org").unwrap();
    supervisor.distrust_site("rust-lang.org").unwrap();
    let error = supervisor.trust_site("dev").unwrap_err();
    assert!(matches!(error, SupervisorError::InvalidSite(_)));
    assert_eq!(*factory.0.lock().unwrap(), ["flutter.dev"]);
    supervisor.stop(Duration::from_secs(5));
    drop(supervisor);

    let factory = Sites::default();
    let _supervisor = Supervisor::start(database.store(), factory.clone()).unwrap();
    assert_eq!(*factory.0.lock().unwrap(), ["flutter.dev"]);
}

/// Hears `heard` once linked, and remembers what it sends.
#[derive(Clone, Default)]
struct Pipe {
    heard: Arc<Mutex<Vec<String>>>,
    /// Those of the last private messages.
    threads: Arc<Mutex<Vec<String>>>,
    sent: Arc<Mutex<Vec<String>>>,
    /// The ids of the approvals.
    asked: Arc<Mutex<Vec<String>>>,
    /// How many times it showed that someone writes.
    writing: Arc<Mutex<usize>>,
    fails: Arc<Mutex<bool>>,
}

impl plugins::Plugin for Pipe {
    fn manifest(&self) -> plugins::Manifest {
        plugins::Telegram.manifest()
    }

    fn test(&self, _: &dyn plugins::Host) -> Result<Text, plugins::Problem> {
        Ok(Text::untranslated("tested"))
    }

    fn messenger(&self) -> Option<&dyn plugins::Messenger> {
        Some(self)
    }
}

impl plugins::Messenger for Pipe {
    fn status(&self, _: &dyn plugins::Host) -> Result<PluginStatus, plugins::Problem> {
        Ok(PluginStatus::On {
            text: Text::untranslated("on"),
        })
    }

    fn receive(&self, _: &dyn plugins::Host) -> Result<Vec<plugins::Incoming>, plugins::Problem> {
        std::thread::sleep(Duration::from_millis(10));
        let heard = std::mem::take(&mut *self.heard.lock().unwrap());
        let approval = |position: &str| {
            let position: usize = position.parse().unwrap();
            self.asked.lock().unwrap()[position].clone()
        };
        let incoming = |text: String| match text.split_once(' ') {
            Some(("reply", text)) => plugins::Incoming::Message {
                text: text.into(),
                thread: self.threads.lock().unwrap().last().cloned(),
            },
            Some(("approve", position)) => plugins::Incoming::Approved {
                id: approval(position),
            },
            Some(("deny", position)) => plugins::Incoming::Denied {
                id: approval(position),
                reason: "nope".into(),
            },
            _ => plugins::Incoming::Message { text, thread: None },
        };
        Ok(heard.into_iter().map(incoming).collect())
    }

    fn send(
        &self,
        _: &dyn plugins::Host,
        message: &plugins::Outgoing<'_>,
    ) -> Result<(), plugins::Problem> {
        if std::mem::take(&mut *self.fails.lock().unwrap()) {
            return Err(plugins::Problem(Text::untranslated("once")));
        }
        let plugins::Outgoing {
            author,
            text,
            thread,
        } = message;
        let place = if thread.is_some() { " (private)" } else { "" };
        self.threads
            .lock()
            .unwrap()
            .extend(thread.map(str::to_owned));
        let text = format!("{author}{place}: {text}");
        self.sent.lock().unwrap().push(text);
        Ok(())
    }

    fn ask(
        &self,
        _: &dyn plugins::Host,
        approval: &plugins::Approval<'_>,
    ) -> Result<String, plugins::Problem> {
        if std::mem::take(&mut *self.fails.lock().unwrap()) {
            return Err(plugins::Problem(Text::untranslated("once")));
        }
        let plugins::Approval {
            author,
            skill,
            mission,
            text,
            ..
        } = approval;
        let mut asked = self.asked.lock().unwrap();
        asked.push(approval.id.into());
        let mission = mission.map(|name| format!(" {name}")).unwrap_or_default();
        let text = format!("{author} asks {skill}{mission}: {text}");
        self.sent.lock().unwrap().push(text);
        Ok((asked.len() - 1).to_string())
    }

    fn settle(
        &self,
        _: &dyn plugins::Host,
        message: &str,
        outcome: plugins::Outcome,
    ) -> Result<(), plugins::Problem> {
        let text = format!("{message} is {outcome:?}");
        self.sent.lock().unwrap().push(text);
        Ok(())
    }

    fn tell(
        &self,
        _: &dyn plugins::Host,
        text: &Text,
        _: Option<&str>,
    ) -> Result<(), plugins::Problem> {
        self.sent.lock().unwrap().push(format!("-: {text}"));
        Ok(())
    }

    fn show_writing(&self, _: &dyn plugins::Host) -> Result<(), plugins::Problem> {
        *self.writing.lock().unwrap() += 1;
        Ok(())
    }
}

impl AgentFactory for Pipe {
    fn brain(&self, _: Option<&str>, _: Meter) -> Result<Box<dyn Brain>, BoxError> {
        struct Echo;
        impl Brain for Echo {
            fn decide(&mut self, context: &Context<'_>) -> Result<Decision, BoxError> {
                Ok(match context.journal.last().map(|entry| &entry.event) {
                    Some(Event::HumanSaid { text, .. }) if text.starts_with("notify") => {
                        Decision::UseSkill {
                            skill: "notify_human".into(),
                            input: text.replace("notify ", ""),
                        }
                    }
                    Some(Event::HumanSaid { text, channel }) if text == "think" => {
                        std::thread::sleep(Duration::from_secs(2));
                        Decision::Say {
                            text: "thought".into(),
                            channel: *channel,
                        }
                    }
                    // An answer in the wrong place.
                    Some(Event::HumanSaid { text, .. }) if text == "whisper" => Decision::Say {
                        text: "psst".into(),
                        channel: Channel::Private,
                    },
                    Some(Event::HumanSaid { text, .. }) if text.starts_with("run ") => {
                        Decision::UseSkill {
                            skill: "run_mission".into(),
                            input: text.replace("run ", ""),
                        }
                    }
                    Some(Event::Requested { text }) => Decision::Say {
                        text: format!("done: {text}"),
                        channel: Channel::Private,
                    },
                    Some(Event::HumanSaid { text, .. }) if text.starts_with("cancel ") => {
                        Decision::UseSkill {
                            skill: "cancel_mission".into(),
                            input: format!("{}\nBe nice", text.replace("cancel ", "")),
                        }
                    }
                    Some(Event::SkillSucceeded { output, .. })
                        if output.starts_with("write_diary") =>
                    {
                        Decision::Say {
                            text: "written".into(),
                            channel: Channel::Private,
                        }
                    }
                    Some(Event::HumanSaid { text, .. }) if text.starts_with("write") => {
                        Decision::UseSkill {
                            skill: "write_diary".into(),
                            input: text.replace("write ", ""),
                        }
                    }
                    Some(Event::HumanSaid { text, channel }) if text == "list tools" => {
                        let names = context.skills.iter().map(|skill| skill.name.as_str());
                        let names: Vec<_> = names.filter(|n| n.contains("write_")).collect();
                        Decision::Say {
                            text: names.join(", "),
                            channel: *channel,
                        }
                    }
                    Some(Event::HumanSaid { text, channel }) if text == "tools?" => Decision::Say {
                        text: context
                            .skills
                            .iter()
                            .any(|skill| skill.name == "write_diary")
                            .to_string(),
                        channel: *channel,
                    },
                    Some(Event::HumanSaid { text, channel }) => Decision::Say {
                        text: format!("re {text}"),
                        channel: *channel,
                    },
                    _ => return Ok(sleep(context)),
                })
            }
        }
        Ok(Box::new(Echo))
    }

    fn skills(&self, _: &Mission) -> Vec<Box<dyn Skill>> {
        Vec::new()
    }

    fn plugins(&self) -> Vec<Arc<dyn plugins::Plugin>> {
        vec![Arc::new(self.clone()), Arc::new(Diary), Arc::new(Toolbox)]
    }
}

/// Gives a tool, that writes what it is asked.
struct Diary;

impl plugins::Plugin for Diary {
    fn manifest(&self) -> plugins::Manifest {
        plugins::Manifest {
            id: "diary".into(),
            ..plugins::Telegram.manifest()
        }
    }

    fn test(&self, _: &dyn plugins::Host) -> Result<Text, plugins::Problem> {
        Ok(Text::untranslated("ready"))
    }

    fn tools(&self, _: &dyn plugins::Host) -> Vec<plugins::Tool> {
        vec![plugins::Tool {
            name: "write_diary".into(),
            description: String::new(),
            requires_approval: true,
            input: None,
        }]
    }

    fn check(&self, _: &dyn plugins::Host, _: &str, input: &str) -> Result<(), plugins::Problem> {
        match input {
            "nonsense" => Err(plugins::Problem(Text::untranslated("unreadable"))),
            _ => Ok(()),
        }
    }

    fn run(
        &self,
        _: &dyn plugins::Host,
        tool: &str,
        input: &str,
    ) -> Result<String, plugins::Problem> {
        Ok(format!("{tool}: {input}"))
    }
}

#[test]
fn plugins_are_linked_to_the_general_channel() {
    let database = Database::new();
    let pipe = Pipe::default();
    let hear = |text: &str| pipe.heard.lock().unwrap().push(text.into());
    let sent = |count: usize| {
        eventually(|| {
            let sent = pipe.sent.lock().unwrap().clone();
            (sent.len() >= count).then_some(sent)
        })
    };
    let supervisor = Supervisor::start(database.store(), pipe.clone()).unwrap();
    let settings = || [("token".to_owned(), "1".to_owned())].into();
    supervisor.set_up_plugin("telegram", settings()).unwrap();

    hear("Anyone?");
    assert!(sent(1)[0].starts_with("-: Message not delivered"));
    let ada = supervisor.create_colleague("Ada", "", None).unwrap();
    hear("Hi");
    assert_eq!(sent(2)[1], "Ada: re Hi");
    // Private conversations stay so.
    let say = Action::Say {
        text: "secret".into(),
        channel: Channel::Private,
    };
    supervisor
        .act(ada.conversation.overview.mission.id(), say)
        .unwrap();
    supervisor.announce("From the app").unwrap();
    assert_eq!(sent(3)[2], "Ada: re From the app");

    // It starts again with the program, without repeating anything.
    supervisor.stop(Duration::from_secs(5));
    drop(supervisor);
    let supervisor = Supervisor::start(database.store(), pipe.clone()).unwrap();
    hear("Back");
    assert_eq!(sent(4).len(), 4);
    assert_eq!(sent(4)[3], "Ada: re Back");

    supervisor.remove_plugin("telegram").unwrap();
    std::thread::sleep(Duration::from_millis(50));
    hear("Too late");
    supervisor.announce("Nobody hears").unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(sent(4).len(), 4);
    assert_eq!(*pipe.heard.lock().unwrap(), ["Too late"]);
}

#[test]
fn replies_are_seen_coming() {
    let database = Database::new();
    let pipe = Pipe::default();
    let supervisor = Supervisor::start(database.store(), pipe.clone()).unwrap();
    let ada = supervisor.create_colleague("Ada", "", None).unwrap();
    let settings = [("token".to_owned(), "1".to_owned())].into();
    supervisor.set_up_plugin("telegram", settings).unwrap();
    let sent = || pipe.sent.lock().unwrap().clone();

    // Not when the human is in the app.
    let say = Action::Say {
        text: "think".into(),
        channel: Channel::Private,
    };
    let id = ada.conversation.overview.mission.id();
    supervisor.act(id, say).unwrap();
    wait_for(&supervisor, id, is_sleeping);
    assert_eq!(*pipe.writing.lock().unwrap(), 0);

    pipe.heard.lock().unwrap().push("think".into());
    eventually(|| (*pipe.writing.lock().unwrap() > 0).then_some(()));
    assert!(sent().is_empty());
    eventually(|| (sent() == ["Ada: thought"]).then_some(()));
    // Once is enough for so short a time.
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(*pipe.writing.lock().unwrap(), 1);
}

#[test]
fn answers_go_where_the_human_wrote_from() {
    let database = Database::new();
    let pipe = Pipe::default();
    let supervisor = Supervisor::start(database.store(), pipe.clone()).unwrap();
    let ada = supervisor.create_colleague("Ada", "", None).unwrap();
    let conversation = ada.conversation.overview.mission.id();
    let mission = supervisor
        .create_mission(ada.colleague.id(), "Read mails", None)
        .unwrap();
    let mission = mission.overview.mission.id();
    supervisor.act(mission, Action::Submit).unwrap();
    supervisor.act(mission, Action::Activate).unwrap();
    let settings = [("token".to_owned(), "1".to_owned())].into();
    supervisor.set_up_plugin("telegram", settings).unwrap();
    let hear = |text: &str| pipe.heard.lock().unwrap().push(text.into());
    let sent = |count: usize| {
        eventually(|| {
            let sent = pipe.sent.lock().unwrap().clone();
            (sent.len() >= count).then_some(sent)
        })
    };
    let say = |id: Uuid, text: &str| {
        let say = Action::Say {
            text: text.into(),
            channel: Channel::Private,
        };
        supervisor.act(id, say).unwrap();
    };

    // Even if the colleague answers in private.
    hear("whisper");
    assert_eq!(sent(1)[0], "Ada (private): psst");
    hear("Hi");
    assert_eq!(sent(2)[1], "Ada: re Hi");

    // Or asks its mission, whose other messages stay in the app.
    hear(&format!("run {mission}\nAny mail?"));
    assert_eq!(sent(3)[2], "Ada (private): done: Any mail?");
    say(mission, "Hello");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(sent(3).len(), 3);

    // Until the human is back in the app.
    say(conversation, "whisper");
    supervisor.announce("whisper").unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(sent(3).len(), 3);
    hear("whisper");
    assert_eq!(sent(4)[3], "Ada (private): psst");
    supervisor.announce("whisper").unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(sent(4).len(), 4);
}

#[test]
fn colleagues_notify_the_human_once_a_plugin_is_linked() {
    let database = Database::new();
    let pipe = Pipe::default();
    let supervisor = Supervisor::start(database.store(), pipe.clone()).unwrap();
    let ada = supervisor.create_colleague("Ada", "", None).unwrap();
    let id = ada.conversation.overview.mission.id();
    let ask = |text: &str| {
        let say = Action::Say {
            text: text.into(),
            channel: Channel::Private,
        };
        supervisor.act(id, say).unwrap();
    };
    let outcome = |position: usize| {
        eventually(|| {
            let journal = supervisor.journal(id, 0, 100).unwrap();
            let mut outcomes = journal.into_iter().filter_map(|entry| match entry.event {
                Event::SkillSucceeded { output, .. } => Some(Ok(output)),
                Event::SkillFailed { error, .. } => Some(Err(error)),
                _ => None,
            });
            outcomes.nth(position)
        })
    };

    ask("notify 7 °C");
    assert!(outcome(0).unwrap_err().contains("connectors"));

    let settings = [("token".to_owned(), "1".to_owned())].into();
    supervisor.set_up_plugin("telegram", settings).unwrap();
    eventually(|| {
        let plugin = supervisor.administration().unwrap().plugins.remove(0);
        matches!(plugin.status, PluginStatus::On { .. }).then_some(())
    });
    ask("notify 7 °C");
    assert_eq!(outcome(1).unwrap(), "sent through Telegram");
    assert_eq!(*pipe.sent.lock().unwrap(), ["Ada (private): 7 °C"]);

    // Its colleague gets the reply, and what it is about.
    supervisor.create_colleague("Bob", "", None).unwrap();
    let sent = |count: usize| {
        eventually(|| {
            let sent = pipe.sent.lock().unwrap().clone();
            (sent.len() >= count).then_some(sent)
        })
    };
    let hear = |text: &str| pipe.heard.lock().unwrap().push(text.into());
    hear("reply Thanks");
    assert_eq!(sent(2)[1], "Ada (private): re > 7 °C\n\nThanks");
    hear("reply And tomorrow?");
    assert_eq!(sent(3)[2], "Ada (private): re And tomorrow?");
    // Not the general channel.
    assert!(supervisor.general(10).unwrap().is_empty());

    // Until the human is back in the app.
    ask("I am here");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(sent(3).len(), 3);
    hear("reply Out again");
    assert_eq!(sent(4)[3], "Ada (private): re Out again");

    // Nobody else gets it once the colleague is deleted.
    supervisor.delete_colleague(ada.colleague.id()).unwrap();
    hear("reply Still there?");
    assert!(sent(5)[4].starts_with("-: Message not delivered"));
}

#[test]
fn colleagues_use_the_tools_of_plugins_once_set_up() {
    let database = Database::new();
    let supervisor = Supervisor::start(database.store(), Pipe::default()).unwrap();
    let ada = supervisor.create_colleague("Ada", "", None).unwrap();
    let id = ada.conversation.overview.mission.id();
    let last = |text: &str| {
        // Nothing else must be written meanwhile.
        let from = wait_for(&supervisor, id, is_idle_or_sleeping)
            .overview
            .journal_len;
        let say = Action::Say {
            text: text.into(),
            channel: Channel::Private,
        };
        supervisor.act(id, say).unwrap();
        // What follows the message.
        eventually(|| supervisor.journal(id, from + 1, 1).unwrap().pop()).event
    };
    let sees_it = || match last("tools?") {
        Event::AgentSaid { text, .. } => text == "true",
        event => panic!("{event:?}"),
    };
    assert!(!sees_it());
    assert!(matches!(last("write hello"), Event::SkillFailed { .. }));

    let settings = [("token".to_owned(), "1".to_owned())].into();
    supervisor.set_up_plugin("diary", settings).unwrap();
    assert!(sees_it());
    assert!(
        matches!(last("write nonsense"), Event::SkillFailed { error, .. } if error == "unreadable")
    );
    assert!(matches!(
        last("write hello"),
        Event::ApprovalRequested { .. }
    ));
    let request = wait_for(&supervisor, id, is_awaiting_approval)
        .pending_request()
        .unwrap();
    supervisor.act(id, Action::Approve { request }).unwrap();
    eventually(|| {
        let journal = supervisor.journal(id, request, 10).unwrap();
        let is_done = |event: &Event| matches!(event, Event::SkillSucceeded { output, .. } if output == "write_diary: hello");
        journal
            .iter()
            .any(|entry| is_done(&entry.event))
            .then_some(())
    });

    supervisor.remove_plugin("diary").unwrap();
    assert!(!sees_it());
}

#[test]
fn approvals_are_given_from_plugins() {
    let database = Database::new();
    let pipe = Pipe::default();
    let supervisor = Supervisor::start(database.store(), pipe.clone()).unwrap();
    let ada = supervisor.create_colleague("Ada", "", None).unwrap();
    let id = ada.conversation.overview.mission.id();
    let hear = |text: &str| pipe.heard.lock().unwrap().push(text.into());
    let sent = |expected: &[&str]| {
        let expected: Vec<_> = expected.iter().map(ToString::to_string).collect();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let mut sent = pipe.sent.lock().unwrap();
            if sent.len() >= expected.len() || Instant::now() > deadline {
                assert_eq!(*sent, expected);
                sent.clear();
                return;
            }
            drop(sent);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let say = |supervisor: &Supervisor, text: &str| {
        wait_for(supervisor, id, is_idle_or_sleeping);
        let say = Action::Say {
            text: text.into(),
            channel: Channel::Private,
        };
        supervisor.act(id, say).unwrap();
    };
    let settings = || [("token".to_owned(), "1".to_owned())].into();
    supervisor.set_up_plugin("diary", settings()).unwrap();

    // It was already waiting when the plugin is linked, which first fails.
    say(&supervisor, "write one");
    wait_for(&supervisor, id, is_awaiting_approval);
    *pipe.fails.lock().unwrap() = true;
    supervisor.set_up_plugin("telegram", settings()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while pipe.sent.lock().unwrap().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    sent(&["Ada asks write_diary: one"]);

    // What comes out of it is told there too, and a second reply does nothing.
    hear("approve 0");
    hear("deny 0");
    let mut both = eventually(|| {
        let mut sent = pipe.sent.lock().unwrap();
        (sent.len() >= 2).then(|| std::mem::take(&mut *sent))
    });
    both.sort();
    assert_eq!(both, ["0 is Approved", "Ada (private): written"]);

    // From the app, nothing else goes there.
    say(&supervisor, "write two");
    sent(&["Ada asks write_diary: two"]);
    let request = wait_for(&supervisor, id, is_awaiting_approval)
        .pending_request()
        .unwrap();
    supervisor.act(id, Action::Approve { request }).unwrap();
    sent(&["1 is Approved"]);

    // An old one never approves what is asked now.
    say(&supervisor, "write three");
    sent(&["Ada asks write_diary: three"]);
    hear("approve 1");
    std::thread::sleep(Duration::from_millis(200));
    sent(&[]);
    wait_for(&supervisor, id, is_awaiting_approval);

    // Not asked again after a restart, but still settled.
    supervisor.stop(Duration::from_secs(5));
    drop(supervisor);
    let supervisor = Supervisor::start(database.store(), pipe.clone()).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    sent(&[]);
    hear("deny 2");
    sent(&["2 is Denied"]);
    let journal = supervisor.journal(id, 0, 100).unwrap();
    assert!(journal.iter().any(
        |entry| matches!(&entry.event, Event::ApprovalDenied { reason, .. } if reason == "nope")
    ));

    // It is clear which mission would change.
    let mission = supervisor
        .create_mission(ada.colleague.id(), "Read mails", None)
        .unwrap();
    let mission = mission.overview.mission.id();
    say(&supervisor, &format!("cancel {mission}"));
    sent(&["Ada asks cancel_mission Read mails: Read mails"]);
    supervisor.act(id, Action::Pause).unwrap();
    sent(&["3 is Outdated"]);
    supervisor.act(id, Action::Resume).unwrap();
    sent(&["Ada asks cancel_mission Read mails: Read mails"]);
    supervisor.delete_colleague(ada.colleague.id()).unwrap();
    sent(&["4 is Outdated"]);
}

/// Gives tools that nobody knows in advance.
struct Toolbox;

impl plugins::Plugin for Toolbox {
    fn manifest(&self) -> plugins::Manifest {
        plugins::Manifest {
            id: "box".into(),
            has_choice: true,
            ..plugins::Telegram.manifest()
        }
    }

    fn test(&self, _: &dyn plugins::Host) -> Result<Text, plugins::Problem> {
        Ok(Text::untranslated("ready"))
    }

    fn tools(&self, _: &dyn plugins::Host) -> Vec<plugins::Tool> {
        let long = format!("write_{}", "x".repeat(100));
        let names = [
            "write_a.b",
            "write_a b",
            long.as_str(),
            &format!("{long}y"),
            "write_unused",
        ];
        let tools = names.map(|name| plugins::Tool {
            name: name.into(),
            description: String::new(),
            requires_approval: true,
            input: None,
        });
        tools.into()
    }

    fn run(&self, _: &dyn plugins::Host, tool: &str, _: &str) -> Result<String, plugins::Problem> {
        Ok(tool.into())
    }
}

#[test]
fn only_chosen_tools_are_given_with_names_for_models() {
    let database = Database::new();
    let supervisor = Supervisor::start(database.store(), Pipe::default()).unwrap();
    let ada = supervisor.create_colleague("Ada", "", None).unwrap();
    let new = protocol::NewAccount {
        name: "Work".into(),
        values: [("token".to_owned(), "1".to_owned())].into(),
    };
    supervisor.add_account("box", new).unwrap();
    let tools = || {
        let id = ada.conversation.overview.mission.id();
        let from = wait_for(&supervisor, id, is_idle_or_sleeping)
            .overview
            .journal_len;
        let say = Action::Say {
            text: "list tools".into(),
            channel: Channel::Private,
        };
        supervisor.act(id, say).unwrap();
        match eventually(|| supervisor.journal(id, from + 1, 1).unwrap().pop()).event {
            Event::AgentSaid { text, .. } => text,
            event => panic!("{event:?}"),
        }
    };
    assert_eq!(tools(), "");
    let long = format!("write_{}", "x".repeat(100));
    let names = ["write_a.b", "write_a b", long.as_str(), &format!("{long}y")];
    let choice = names.map(|name| (name.to_owned(), protocol::ToolAccess::Always));
    supervisor
        .choose_tools("box__work", &choice.into())
        .unwrap();
    let expected = format!(
        "write_a_b__work, 2_write_a_b__work, write_{}__work, 2_write_{}__work",
        "x".repeat(52),
        "x".repeat(50)
    );
    assert_eq!(tools(), expected);
}

#[test]
fn accounts_are_for_some_colleagues() {
    let database = Database::new();
    let supervisor = Supervisor::start(database.store(), Pipe::default()).unwrap();
    let token = || [("token".to_owned(), "1".to_owned())].into();
    let new = |name: &str| protocol::NewAccount {
        name: name.into(),
        values: token(),
    };
    let accounts = |supervisor: &Supervisor| {
        let mut plugins = supervisor.administration().unwrap().plugins;
        plugins.remove(1).accounts
    };
    let [ada, bob] =
        ["Ada", "Bob"].map(|name| supervisor.create_colleague(name, "", None).unwrap());

    supervisor.set_up_plugin("diary", token()).unwrap();
    supervisor
        .add_account("diary", new(" Équipe n° 2 "))
        .unwrap();
    for name in ["équipe N° 2", " ", &"a".repeat(41)] {
        let refused = supervisor.add_account("diary", new(name));
        assert!(matches!(refused, Err(SupervisorError::InvalidAccount(_))));
    }
    // A messenger is for the human.
    let refused = supervisor.add_account("telegram", new("Work"));
    assert!(matches!(refused, Err(SupervisorError::InvalidAccount(_))));
    let id = "diary__equipe_n_2";
    let ids: Vec<_> = accounts(&supervisor).into_iter().map(|a| a.id).collect();
    assert_eq!(ids, ["diary", id]);

    let tools = |supervisor: &Supervisor, colleague: &ColleagueView| {
        let id = colleague.conversation.overview.mission.id();
        let from = wait_for(supervisor, id, is_idle_or_sleeping)
            .overview
            .journal_len;
        let say = Action::Say {
            text: "list tools".into(),
            channel: Channel::Private,
        };
        supervisor.act(id, say).unwrap();
        match eventually(|| supervisor.journal(id, from + 1, 1).unwrap().pop()).event {
            Event::AgentSaid { text, .. } => text,
            event => panic!("{event:?}"),
        }
    };
    let both = "write_diary, write_diary__equipe_n_2";
    assert_eq!(tools(&supervisor, &ada), both);
    assert_eq!(tools(&supervisor, &bob), both);

    let details = |colleagues| protocol::AccountDetails {
        name: "Work".into(),
        colleagues,
    };
    let only_ada = || details(Some(vec![ada.colleague.id()]));
    supervisor.change_account(id, only_ada()).unwrap();
    assert_eq!(tools(&supervisor, &ada), both);
    assert_eq!(tools(&supervisor, &bob), "write_diary");
    let unknown = supervisor.change_account(id, details(Some(vec![Uuid::new_v4()])));
    assert!(matches!(unknown, Err(SupervisorError::UnknownColleague(_))));
    let unknown = supervisor.change_account("telegram", details(None));
    assert!(matches!(unknown, Err(SupervisorError::UnknownPlugin(_))));

    // This outlives the program, and new settings.
    supervisor.set_up_plugin(id, token()).unwrap();
    supervisor.stop(Duration::from_secs(5));
    drop(supervisor);
    let supervisor = Supervisor::start(database.store(), Pipe::default()).unwrap();
    assert_eq!(accounts(&supervisor)[1].name, "Work");
    assert_eq!(tools(&supervisor, &ada), both);
    assert_eq!(tools(&supervisor, &bob), "write_diary");

    supervisor.delete_colleague(ada.colleague.id()).unwrap();
    assert_eq!(accounts(&supervisor)[1].colleagues, Some(vec![]));
    supervisor.change_account(id, details(None)).unwrap();
    supervisor.remove_plugin("diary").unwrap();
    assert_eq!(tools(&supervisor, &bob), "write_diary__equipe_n_2");
}

/// Finds what the test puts in it. Its position counts what was found.
#[derive(Clone, Default)]
struct Outside {
    news: Arc<Mutex<Vec<String>>>,
    asked: Arc<Mutex<Vec<Option<String>>>>,
    /// Locked to make it wait.
    gate: Arc<Mutex<()>>,
}

impl Watch for Outside {
    fn name(&self) -> &str {
        "news"
    }

    fn description(&self) -> &str {
        ""
    }

    fn look(&self, since: Option<&str>) -> Result<News, BoxError> {
        self.asked.lock().unwrap().push(since.map(str::to_owned));
        drop(self.gate.lock().unwrap());
        let news = self.news.lock().unwrap().clone();
        let known = since.map_or(news.len(), |since| since.parse().unwrap());
        if news.last().is_some_and(|last| last == "fail") {
            return Err("failed".into());
        }
        Ok(News {
            position: news.len().to_string(),
            text: (news.len() > known).then(|| news[known..].join(",")),
        })
    }
}

impl AgentFactory for Outside {
    fn brain(&self, _: Option<&str>, _: Meter) -> Result<Box<dyn Brain>, BoxError> {
        struct Follower;
        impl Brain for Follower {
            fn decide(&mut self, context: &Context<'_>) -> Result<Decision, BoxError> {
                Ok(match context.journal.last().map(|entry| &entry.event) {
                    None if context.mission.objective() == "Test" => Decision::Follow {
                        signals: context.signals.iter().map(|s| s.name.clone()).collect(),
                    },
                    _ => sleep(context),
                })
            }
        }
        Ok(Box::new(Follower))
    }

    fn skills(&self, _: &Mission) -> Vec<Box<dyn Skill>> {
        Vec::new()
    }

    fn watches(&self) -> Vec<Arc<dyn Watch>> {
        vec![Arc::new(self.clone())]
    }

    fn watch_pause(&self) -> Duration {
        Duration::from_millis(5)
    }

    fn plugins(&self) -> Vec<Arc<dyn plugins::Plugin>> {
        vec![Arc::new(Bell)]
    }
}

/// Rings once, when it is set up.
struct Bell;

impl plugins::Plugin for Bell {
    fn manifest(&self) -> plugins::Manifest {
        plugins::Telegram.manifest()
    }

    fn test(&self, _: &dyn plugins::Host) -> Result<Text, plugins::Problem> {
        Ok(Text::untranslated("ready"))
    }

    fn signals(&self) -> Vec<plugins::Signal> {
        vec![plugins::Signal {
            name: "bell".into(),
            description: String::new(),
        }]
    }

    fn look(
        &self,
        _: &dyn plugins::Host,
        _: &str,
        since: Option<&str>,
    ) -> Result<plugins::News, plugins::Problem> {
        Ok(plugins::News {
            position: "rung".into(),
            text: since.is_none().then(|| "ding".into()),
        })
    }
}

#[test]
fn signals_wake_up_those_who_follow_them() {
    let database = Database::new();
    let world = Outside::default();
    let supervisor = Supervisor::start(database.store(), world.clone()).unwrap();
    // Already there: this is not new.
    eventually(|| (!world.asked.lock().unwrap().is_empty()).then_some(()));
    let settings = || [("token".to_owned(), "1".to_owned())].into();
    supervisor.set_up_plugin("telegram", settings()).unwrap();
    // It rings before anyone follows it.
    let store = database.store();
    eventually(|| store.plugin_state("telegram", "signal-bell").unwrap());
    let id = activate(&supervisor);
    wait_for(&supervisor, id, is_sleeping);
    let told = |supervisor: &Supervisor| {
        let journal = supervisor.journal(id, 0, 100).unwrap();
        let texts = journal.into_iter().filter_map(|entry| match entry.event {
            Event::Signaled { signal, text } => Some(format!("{signal}: {text}")),
            _ => None,
        });
        texts.collect::<Vec<_>>()
    };
    let expect = |supervisor: &Supervisor, last: &str| {
        eventually(|| {
            told(supervisor)
                .last()
                .is_some_and(|text| text == last)
                .then_some(())
        });
    };

    let add = |text: &str| world.news.lock().unwrap().push(text.into());
    add("a");
    expect(&supervisor, "news: a");
    wait_for(&supervisor, id, is_sleeping);
    // The conversation follows nothing.
    let ada = &supervisor.colleagues().unwrap()[0];
    assert_eq!(ada.conversation.overview.journal_len, 0);

    // Setting it up again starts from nothing.
    supervisor.set_up_plugin("telegram", settings()).unwrap();
    expect(&supervisor, "bell: ding");

    // Failures are tried again from the same position.
    add("fail");
    std::thread::sleep(Duration::from_millis(30));
    world.news.lock().unwrap().pop();
    add("b");
    expect(&supervisor, "news: b");

    // What happens while the program is stopped is told once it restarts.
    // This includes what was just found, but could not be told.
    let gate = world.gate.lock().unwrap();
    let count = world.asked.lock().unwrap().len();
    eventually(|| (world.asked.lock().unwrap().len() > count).then_some(()));
    add("c");
    assert!(supervisor.stop(Duration::from_secs(5)));
    let stopped = Arc::downgrade(&supervisor);
    drop(supervisor);
    drop(gate);
    eventually(|| stopped.upgrade().is_none().then_some(()));
    let supervisor = Supervisor::start(database.store(), world.clone()).unwrap();
    expect(&supervisor, "news: c");
    let news: Vec<_> = told(&supervisor);
    let count = news.iter().filter(|text| text.starts_with("news")).count();
    assert_eq!(count, 3, "{news:?}");
}

#[test]
fn plugins_try_again_when_they_fail() {
    let database = Database::new();
    let pipe = Pipe::default();
    let supervisor = Supervisor::start(database.store(), pipe.clone()).unwrap();
    supervisor.create_colleague("Ada", "", None).unwrap();
    let settings = [("token".to_owned(), "1".to_owned())].into();
    supervisor.set_up_plugin("telegram", settings).unwrap();
    *pipe.fails.lock().unwrap() = true;
    supervisor.announce("Hi").unwrap();
    // Longer than the first pause.
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while pipe.sent.lock().unwrap().is_empty() {
        assert!(std::time::Instant::now() < deadline, "it gave up");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(*pipe.sent.lock().unwrap(), ["Ada: re Hi"]);
}

/// Does a sprint of two steps, then waits.
fn sprinter(context: &Context<'_>) -> Decision {
    if context.mission.is_conversation() {
        return Decision::Wait;
    }
    match (context.journal.len(), context.sprint) {
        (0, _) => Decision::PlanSprint {
            steps: vec!["Read".into(), "Write".into()],
        },
        (1, _) => Decision::AskHuman {
            question: "Go?".into(),
        },
        (_, Some(_)) => Decision::FinishStep,
        _ => sleep(context),
    }
}

#[test]
fn sprint_of_a_mission_is_followed_from_the_conversation() {
    let database = Database::new();
    let supervisor = database.start(sprinter);
    let id = activate(&supervisor);
    let view = wait_for(&supervisor, id, is_awaiting_answer);
    let sprint = view.overview.sprint.clone().unwrap();
    assert_eq!(sprint.current(), Some(0));
    let answer = Action::Answer {
        request: view.pending_request().unwrap(),
        answer: "Yes".into(),
    };
    supervisor.act(id, answer).unwrap();
    let view = wait_for(&supervisor, id, is_sleeping);
    assert_eq!(view.overview.sprint, None);

    let ada = supervisor.colleagues().unwrap().swap_remove(0);
    let talk = ada.conversation.overview.mission.id();
    let steps = eventually(|| {
        let journal = supervisor.journal(talk, 0, 100).unwrap();
        let steps: Vec<_> = journal
            .into_iter()
            .filter_map(|entry| match entry.event {
                Event::MissionReported {
                    report: Report::Sprint { sprint },
                    ..
                } => Some(sprint.current()),
                _ => None,
            })
            .collect();
        (steps.len() == 3).then_some(steps)
    });
    assert_eq!(steps, [Some(0), Some(1), None]);
    // Only the question is.
    assert_eq!(supervisor.colleagues().unwrap()[0].unread, 1);
}

/// Opens the same project as others, notes how many of their activities it knows, then
/// waits.
fn work_together(context: &Context<'_>) -> Decision {
    let known = context.project.map(|open| open.history.len());
    match (context.journal.last().map(|entry| &entry.event), known) {
        (Some(Event::ProjectOpened { .. }), Some(known)) => Decision::NoteProject {
            text: format!("I see {known}"),
        },
        (Some(Event::ProjectNoted { .. } | Event::Idled), _) => Decision::Wait,
        _ => Decision::OpenProject {
            name: "Report".into(),
        },
    }
}

#[test]
fn colleagues_who_create_a_project_at_the_same_time_share_it() {
    /// All decide before any project exists.
    fn all_at_once(context: &Context<'_>) -> Decision {
        match context.journal.last().map(|entry| &entry.event) {
            Some(Event::HumanSaid { .. }) => {
                assert!(context.projects.is_empty());
                std::thread::sleep(Duration::from_millis(300));
                let name = context.colleague.unwrap().name();
                let name = if name == "Ada" {
                    "ÉTÉ 2027"
                } else {
                    "été 2027"
                };
                Decision::OpenProject { name: name.into() }
            }
            _ => Decision::Wait,
        }
    }
    let database = Database::new();
    let supervisor = database.start(all_at_once);
    for name in ["Ada", "Bob", "Zoé"] {
        supervisor.create_colleague(name, "", None).unwrap();
    }
    supervisor.announce("Create it").unwrap();
    let project = eventually(|| {
        let mut projects = supervisor.projects().unwrap();
        assert!(projects.len() <= 1, "{projects:?}");
        let (project, _) = projects.pop()?;
        // Each one is asked, then joins.
        (project.history_len == 6).then_some(project)
    });
    let history = supervisor
        .project_history(project.project.id, 0, 100)
        .unwrap();
    let mut authors: Vec<_> = history
        .into_iter()
        .filter(|line| line.action == ProjectAction::Joined)
        .map(|line| line.author.unwrap().name)
        .collect();
    authors.sort();
    assert_eq!(authors, ["Ada", "Bob", "Zoé"]);
}

#[test]
fn colleagues_know_who_else_hears_the_human() {
    fn name_others(context: &Context<'_>) -> Decision {
        match context.journal.last().map(|entry| &entry.event) {
            Some(Event::HumanSaid { channel, .. }) => Decision::Say {
                text: format!("with {}", context.others.join(", ")),
                channel: *channel,
            },
            _ => Decision::Wait,
        }
    }
    let database = Database::new();
    let supervisor = database.start(name_others);
    let [_, _, zoe] = ["Ada", "Bob", "Zoé"].map(|name| {
        let view = supervisor.create_colleague(name, "", None).unwrap();
        view.conversation.overview.mission.id()
    });
    // It does not hear anything for now.
    supervisor.act(zoe, Action::Pause).unwrap();
    supervisor.announce("Hello").unwrap();
    let mut said = eventually(|| {
        let messages = supervisor.general(10).unwrap();
        let said = messages.into_iter().filter(|it| it.author.is_some());
        let said: Vec<_> = said.map(|message| message.text).collect();
        (said.len() == 2).then_some(said)
    });
    said.sort();
    assert_eq!(said, ["with Ada", "with Bob"]);
}

#[test]
fn colleagues_see_what_others_already_answered() {
    // Zoé waits for the others, and Bob for Ada. They look again when told so.
    fn take_turns(context: &Context<'_>) -> Decision {
        let has_answered = |entry: &Entry| matches!(entry.event, Event::AgentSaid { .. });
        let heard = context.journal.iter().rposition(|entry| {
            matches!(&entry.event, Event::HumanSaid { channel, .. } if *channel == Channel::General)
        });
        let Some(heard) = heard else {
            return Decision::Wait;
        };
        if context.journal[heard..].iter().any(has_answered) {
            return Decision::Wait;
        }
        let name = context.colleague.unwrap().name();
        let expected = ["Ada", "Bob", "Zoé"].iter().position(|it| *it == name);
        if context.replies.len() < expected.unwrap() {
            return Decision::Wait;
        }
        let seen: Vec<_> = (context.replies.iter())
            .map(|reply| format!("{} ({})", reply.author, reply.text.len()))
            .collect();
        Decision::Say {
            text: format!("after {}", seen.join(", ")),
            channel: Channel::General,
        }
    }
    let database = Database::new();
    let supervisor = database.start(take_turns);
    let ids = ["Ada", "Bob", "Zoé"].map(|name| {
        let view = supervisor.create_colleague(name, "", None).unwrap();
        view.conversation.overview.mission.id()
    });
    // Neither what was answered before nor what one said itself is shown.
    for _ in 0..2 {
        supervisor.announce("Hello").unwrap();
        let said = |count: usize| {
            eventually(|| {
                let messages = supervisor.general(10).unwrap();
                let last = messages.iter().rposition(|it| it.author.is_none()).unwrap();
                let said = messages[last + 1..].iter().map(|it| it.text.clone());
                let said: Vec<_> = said.collect();
                (said.len() >= count).then_some(said)
            })
        };
        for (count, id) in (1..).zip(&ids[1..]) {
            said(count);
            let text = "Look again".into();
            let channel = Channel::Private;
            supervisor.act(*id, Action::Say { text, channel }).unwrap();
        }
        let said = said(3);
        assert_eq!(said, ["after ", "after Ada (6)", "after Ada (6), Bob (13)"]);
    }
}

#[test]
fn colleagues_share_the_history_of_a_project() {
    let database = Database::new();
    let supervisor = database.start(work_together);
    let mut updates = supervisor.subscribe().unwrap();
    let ask = |name: &str, text: &str| {
        let view = supervisor.create_colleague(name, "", None).unwrap();
        let id = view.conversation.overview.mission.id();
        let say = Action::Say {
            text: text.into(),
            channel: Channel::Private,
        };
        supervisor.act(id, say).unwrap();
        eventually(|| {
            let journal = supervisor.journal(id, 0, 100).unwrap();
            matches!(journal.last()?.event, Event::Idled).then_some(())
        });
    };
    ask("Ada", "Start it");
    ask("Zoé", "Go on");

    let projects = supervisor.projects().unwrap();
    assert_eq!(projects.len(), 1, "it is the same: {projects:?}");
    let id = projects[0].0.project.id;
    let history = supervisor.project_history(id, 0, 100).unwrap();
    let lines: Vec<_> = history
        .iter()
        .map(|line| {
            let author = line.author.as_ref().map(|author| author.name.as_str());
            let text = match &line.action {
                ProjectAction::Requested { text } | ProjectAction::Noted { text } => text.as_str(),
                ProjectAction::Joined => "joined",
                other => panic!("unexpected {other:?}"),
            };
            (author, text)
        })
        .collect();
    let expected = [
        (None, "Start it"),
        (Some("Ada"), "joined"),
        (Some("Ada"), "I see 2"),
        (None, "Go on"),
        (Some("Zoé"), "joined"),
        (Some("Zoé"), "I see 5"),
    ];
    assert_eq!(lines, expected);
    let received = std::iter::from_fn(|| updates.try_recv().ok());
    assert!(
        received
            .into_iter()
            .any(|update| update == Update::Project { id })
    );

    supervisor.delete_project(id, false).unwrap();
    assert!(matches!(
        supervisor.project_history(id, 0, 1),
        Err(SupervisorError::UnknownProject(_))
    ));
}

/// Makes a document from a file for a project, has it reviewed, then waits. Agents work in
/// this workspace.
struct Office(Workspace);

impl AgentFactory for Office {
    fn brain(&self, _: Option<&str>, _: Meter) -> Result<Box<dyn Brain>, BoxError> {
        #[derive(Default)]
        struct Writer(usize);
        impl Brain for Writer {
            fn decide(&mut self, context: &Context<'_>) -> Result<Decision, BoxError> {
                let folder = context.project.and_then(|open| open.folder.clone());
                let folder = folder.unwrap_or_default();
                let skill = |skill: &str, input: String| Decision::UseSkill {
                    skill: skill.into(),
                    input,
                };
                self.0 += 1;
                Ok(match self.0 {
                    1 => Decision::OpenProject {
                        name: "Ventes".into(),
                    },
                    2 => skill("read_file", "may.csv".into()),
                    3 => skill("create_file", format!("{folder}/travail/a.typ\nTea: 900")),
                    4 => skill("create_pdf", format!("{folder}/travail/a.typ")),
                    5 => Decision::RequestReview {
                        files: vec![format!("{folder}/livrables/a.pdf")],
                    },
                    _ => Decision::Wait,
                })
            }

            fn review(&mut self, dossier: &Dossier<'_>) -> Result<ReviewDecision, BoxError> {
                assert_eq!(dossier.requests, ["Report on may"]);
                assert_eq!(dossier.documents[0].pages.len(), 1);
                let [source] = dossier.sources else {
                    panic!("{:?}", dossier.sources);
                };
                Ok(ReviewDecision::Conclude {
                    checks: Vec::new(),
                    findings: vec![Finding {
                        quote: dossier.documents[0].text.clone(),
                        problem: "false".into(),
                        evidence: source.content.clone().unwrap(),
                    }],
                })
            }
        }
        Ok(Box::new(Writer::default()))
    }

    fn skills(&self, mission: &Mission) -> Vec<Box<dyn Skill>> {
        self.0.skills(mission.colleague_id().unwrap())
    }

    fn workspace(&self) -> Option<Workspace> {
        Some(self.0.clone())
    }
}

/// Joins the project that the human prepared, then tells what is explained there.
fn learn(context: &Context<'_>) -> Decision {
    match (
        context.journal.last().map(|entry| &entry.event),
        context.project,
    ) {
        (Some(Event::Idled), _) => Decision::Wait,
        (Some(Event::AgentSaid { .. }), _) => Decision::Wait,
        (_, None) => Decision::OpenProject {
            name: "ventes".into(),
        },
        (Some(Event::SkillSucceeded { output, .. }), _) => Decision::Say {
            text: output.clone(),
            channel: Channel::Private,
        },
        (_, Some(open)) => Decision::UseSkill {
            skill: "read_file".into(),
            input: open.resources[0].clone(),
        },
    }
}

/// Its agents work on files, and only [`learn`].
struct Library(Workspace);

impl AgentFactory for Library {
    fn workspace(&self) -> Option<Workspace> {
        Some(self.0.clone())
    }

    fn brain(&self, _: Option<&str>, _: Meter) -> Result<Box<dyn Brain>, BoxError> {
        struct Learner;
        impl Brain for Learner {
            fn decide(&mut self, context: &Context<'_>) -> Result<Decision, BoxError> {
                Ok(learn(context))
            }
        }
        Ok(Box::new(Learner))
    }

    fn skills(&self, mission: &Mission) -> Vec<Box<dyn Skill>> {
        self.0.skills(mission.id())
    }
}

#[test]
fn colleagues_learn_from_what_the_human_gives_to_a_project() {
    let database = Database::new();
    let root = std::env::temp_dir().join(format!("api-test-{}", Uuid::new_v4()));
    let workspace = Workspace::open(&root).unwrap();
    let supervisor = Supervisor::start(database.store(), Library(workspace)).unwrap();
    let (project, folder) = supervisor.create_project("Ventes").unwrap();
    let folder = folder.unwrap();
    let path = format!("{folder}/ressources/regles.md");
    supervisor.save_file(&path, b"In euros", false).unwrap();
    let sheet = || std::fs::read_to_string(root.join(&folder).join("projet.md")).unwrap();
    assert_eq!(
        sheet(),
        "# Ventes\n\n## Ressources\n\n- ressources/regles.md\n"
    );

    let view = supervisor.create_colleague("Ada", "", None).unwrap();
    let id = view.conversation.overview.mission.id();
    let say = Action::Say {
        text: "Go".into(),
        channel: Channel::Private,
    };
    supervisor.act(id, say).unwrap();
    let said = eventually(|| {
        let journal = supervisor.journal(id, 0, 100).unwrap();
        journal.into_iter().find_map(|entry| match entry.event {
            Event::AgentSaid { text, .. } => Some(text),
            _ => None,
        })
    });
    assert_eq!(said, "In euros");
    supervisor
        .rename_project(project.project.id, "Sales")
        .unwrap();
    assert!(sheet().starts_with("# Sales\n"));
    drop(supervisor);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn project_has_a_folder_with_its_sources_and_documents() {
    let database = Database::new();
    let store = database.store();
    let root = std::env::temp_dir().join(format!("api-test-{}", Uuid::new_v4()));
    let workspace = Workspace::open(&root).unwrap();
    std::fs::write(root.join("may.csv"), "Tea;800").unwrap();
    let supervisor = Supervisor::start(store, Office(workspace)).unwrap();

    let view = supervisor.create_colleague("Ada", "", None).unwrap();
    let id = view.conversation.overview.mission.id();
    let say = Action::Say {
        text: "Report on may".into(),
        channel: Channel::Private,
    };
    supervisor.act(id, say).unwrap();
    let findings = eventually(|| {
        let journal = supervisor.journal(id, 0, 100).unwrap();
        matches!(journal.last()?.event, Event::Idled).then_some(())?;
        journal.into_iter().find_map(|entry| match entry.event {
            Event::Reviewed { findings, .. } => Some(findings),
            _ => None,
        })
    });
    assert_eq!(findings[0].quote, "Tea: 900");
    assert_eq!(findings[0].evidence, "Tea;800");

    let (project, folder) = supervisor.projects().unwrap().remove(0);
    let path = folder.unwrap();
    let folder = root.join(&path);
    let source = std::fs::read_to_string(folder.join("sources/may.csv")).unwrap();
    assert_eq!(source, "Tea;800");
    let sheet = std::fs::read_to_string(folder.join("projet.md")).unwrap();
    assert!(sheet.starts_with("# Ventes\n\n## Demandes\n\n"), "{sheet}");
    let rest =
        ":\n\n> Report on may\n\n## Sources\n\n- may.csv\n\n## Livrables\n\n- livrables/a.pdf\n";
    assert!(sheet.ends_with(rest), "{sheet}");

    let ada = view.colleague.id();
    let workspace = supervisor.folder("").unwrap();
    assert_eq!(workspace.projects.len(), 1);
    // Projects are not told twice.
    let names: Vec<_> = workspace.entries.iter().map(|entry| &*entry.name).collect();
    assert_eq!(names, ["may.csv"]);
    let made = supervisor.folder(&format!("{path}/livrables/")).unwrap();
    assert_eq!(made.project.unwrap().0.project.id, project.project.id);
    assert_eq!(made.entries[0].name, "a.pdf");
    assert_eq!(made.entries[0].owner, Some(ada));
    assert!(made.projects.is_empty());
    let unknown = supervisor.folder("nothing");
    assert!(matches!(unknown, Err(SupervisorError::UnknownFolder(_))));

    supervisor.delete_project(project.project.id, true).unwrap();
    assert!(!folder.exists() && root.join("may.csv").exists());
    drop(supervisor);
    std::fs::remove_dir_all(root).unwrap();
}

/// Its agents look at the image that they are told about. What they see is the model that they
/// rely on.
struct Gallery(Workspace);

impl AgentFactory for Gallery {
    fn brain(&self, _: Option<&str>, _: Meter) -> Result<Box<dyn Brain>, BoxError> {
        struct Curious;
        impl Brain for Curious {
            fn decide(&mut self, context: &Context<'_>) -> Result<Decision, BoxError> {
                Ok(match context.journal.last().map(|entry| &entry.event) {
                    Some(Event::HumanSaid { text, .. }) => Decision::UseSkill {
                        skill: "look_at_image".into(),
                        input: text.clone(),
                    },
                    Some(Event::SkillSucceeded { output, .. }) => Decision::Say {
                        text: output.clone(),
                        channel: Channel::Private,
                    },
                    _ => Decision::Wait,
                })
            }
        }
        Ok(Box::new(Curious))
    }

    fn models(&self) -> Vec<Model> {
        let model = |id: &str, is_default| Model {
            id: id.into(),
            provider: "test".into(),
            name: id.into(),
            price: None,
            is_default,
        };
        vec![model("usual", true), model("other", false)]
    }

    fn look(
        &self,
        model: Option<&str>,
        mut meter: Meter,
        path: &str,
        question: &str,
    ) -> Result<String, BoxError> {
        meter(Expense {
            model: "eyes".into(),
            input: 1_500,
            cached_input: 0,
            output: 10,
            cost: Some(7_000),
        });
        Ok(format!("{model:?} {path} {question}"))
    }

    fn workspace(&self) -> Option<Workspace> {
        Some(self.0.clone())
    }

    fn skills(&self, _: &Mission) -> Vec<Box<dyn Skill>> {
        Vec::new()
    }
}

#[test]
fn colleagues_look_at_images_with_their_model() {
    let database = Database::new();
    let folder = std::env::temp_dir().join(format!("api-test-{}", Uuid::new_v4()));
    let gallery = Gallery(Workspace::open(&folder).unwrap());
    let supervisor = Supervisor::start(database.store(), gallery).unwrap();
    let ada = supervisor.create_colleague("Ada", "", None).unwrap();
    let id = ada.conversation.overview.mission.id();
    let look = || {
        let from = wait_for(&supervisor, id, is_idle).overview.journal_len;
        let say = Action::Say {
            text: "a b.png\nWhich error?\nWhere?".into(),
            channel: Channel::Private,
        };
        supervisor.act(id, say).unwrap();
        eventually(|| {
            let new = supervisor.journal(id, from, 10).unwrap().into_iter();
            new.map(|entry| entry.event).find_map(|event| match event {
                Event::AgentSaid { text, .. } => Some(text),
                _ => None,
            })
        })
    };
    assert_eq!(look(), "None a b.png Which error?\nWhere?");
    supervisor.set_mission_model(id, Some("other")).unwrap();
    assert_eq!(look(), "Some(\"other\") a b.png Which error?\nWhere?");
    // Both are counted.
    let month = supervisor.administration().unwrap().month;
    assert_eq!((month.requests, month.cost), (2, 14));

    supervisor.stop(Duration::from_secs(5));
    std::fs::remove_dir_all(folder).unwrap();
}

/// Runs what it is told on the computer of the human, then says what came out.
fn run_commands(context: &Context<'_>) -> Decision {
    let last = context.journal.last().map(|entry| &entry.event);
    let say = |text: String| Decision::Say {
        text,
        channel: Channel::Private,
    };
    let is_offered = |name| context.skills.iter().any(|skill| skill.name == name);
    match last {
        Some(Event::HumanSaid { text, .. }) if !is_offered("run_on_computer") => {
            say(format!("no computer for {text}"))
        }
        Some(Event::HumanSaid { text, .. }) => Decision::UseSkill {
            skill: "run_on_computer".into(),
            input: text.clone(),
        },
        Some(Event::SkillSucceeded { output, .. }) => say(format!("ok: {output}")),
        Some(Event::SkillFailed { error, .. }) => say(format!("failed: {error}")),
        _ => Decision::SleepUntil(context.now + Duration::from_secs(3600)),
    }
}

#[test]
fn commands_are_run_by_the_app_that_approves_them() {
    let database = Database::new();
    let supervisor = database.start(run_commands);
    let ada = supervisor.create_colleague("Ada", "", None).unwrap();
    let talk = ada.conversation.overview.mission.id();
    let ask = |text: &str| {
        let say = Action::Say {
            text: text.into(),
            channel: Channel::Private,
        };
        supervisor.act(talk, say).unwrap();
    };
    let said = |start: &str| {
        eventually(|| {
            let journal = supervisor.journal(talk, 0, 1_000).unwrap();
            let mut events = journal.into_iter().map(|entry| entry.event);
            events.find_map(|event| match event {
                Event::AgentSaid { text, .. } if text.starts_with(start) => Some(text),
                _ => None,
            })
        })
    };
    let request = || eventually(|| supervisor.mission(talk).unwrap().pending_request());

    // The human must first allow it on a computer.
    ask("ls");
    said("no computer for ls");
    let computer = Uuid::new_v4();
    let system = "macOS, zsh".into();
    supervisor.offer_computer(computer, protocol::Computer { system });

    // Nobody is even asked.
    ask("sudo ls");
    assert!(said("failed: \"sudo\"").contains("forbidden"));
    ask("ls \u{202e}a");
    said("failed: the command has characters");

    ask("uname");
    let asked = request();
    // Not yet approved.
    assert_eq!(supervisor.claim_command(talk, "uname"), None);
    supervisor
        .act(talk, Action::Approve { request: asked })
        .unwrap();
    let id = eventually(|| supervisor.claim_command(talk, "uname"));
    // Only once, and only this command.
    assert_eq!(supervisor.claim_command(talk, "uname"), None);
    let outcome = |code, output: &str| protocol::CommandOutcome {
        code,
        output: output.into(),
        is_cut: false,
    };
    supervisor
        .finish_command(id, outcome(Some(0), "Darwin\n"))
        .unwrap();
    said("ok: Darwin");
    let again = supervisor.finish_command(id, outcome(Some(0), "Linux"));
    assert!(matches!(again, Err(SupervisorError::UnknownCommand)));

    ask("false");
    let asked = request();
    // Forbidden meanwhile.
    supervisor.block_commands(&["false".into()]).unwrap();
    supervisor
        .act(talk, Action::Approve { request: asked })
        .unwrap();
    said("failed: \"false\"");
    supervisor.block_commands(&[]).unwrap();
    ask("false");
    let asked = request();
    supervisor
        .act(talk, Action::Approve { request: asked })
        .unwrap();
    assert_eq!(supervisor.claim_command(Uuid::new_v4(), "false"), None);
    let id = eventually(|| supervisor.claim_command(talk, "false"));
    supervisor.finish_command(id, outcome(Some(1), "")).unwrap();
    said("failed: the command failed with the code 1");

    supervisor.withdraw_computer(computer);
    ask("date");
    said("no computer for date");

    // Waiting for a computer does not prevent the server from stopping.
    let system = "macOS, zsh".into();
    supervisor.offer_computer(computer, protocol::Computer { system });
    ask("pwd");
    let asked = request();
    let act = std::sync::Arc::clone(&supervisor);
    let approval = std::thread::spawn(move || act.act(talk, Action::Approve { request: asked }));
    eventually(|| supervisor.claim_command(talk, "pwd"));
    assert!(supervisor.stop(Duration::from_secs(5)));
    let _ = approval.join().unwrap();
}
