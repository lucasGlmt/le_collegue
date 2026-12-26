//! Drives the engine with a scripted brain and a simulated clock.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use engine::review::{Document, Dossier, Finding, ReviewDecision};
use engine::{
    Activity, Author as NoteAuthor, BoxError, Brain, Channel, Context, Decision, Engine,
    EngineError, Event, Limits, MAX_MESSAGE, Mission, MissionStatus, OpenProject, Project,
    SignalInfo, Skill, State, StepStatus,
    project::{self, Action},
};
use uuid::Uuid;

/// Plays decisions in order, then fails.
struct Script(VecDeque<Decision>);

impl Brain for Script {
    fn decide(&mut self, _context: &Context<'_>) -> Result<Decision, BoxError> {
        self.0.pop_front().ok_or_else(|| "script is over".into())
    }
}

/// Returns its input, or fails if the input is "fail".
struct Echo {
    name: &'static str,
    requires_approval: bool,
}

impl Skill for Echo {
    fn name(&self) -> &str {
        self.name
    }

    fn description(&self) -> &str {
        "Returns its input."
    }

    fn requires_approval(&self) -> bool {
        self.requires_approval
    }

    fn is_approved(&self, input: &str) -> bool {
        input == "approved before"
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        if input == "fail" {
            return Err("echo failed".into());
        }
        Ok(input.into())
    }
}

const SAFE: Echo = Echo {
    name: "safe",
    requires_approval: false,
};
const SENSITIVE: Echo = Echo {
    name: "sensitive",
    requires_approval: true,
};

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn active_mission() -> Mission {
    let mut mission = Mission::new(Uuid::new_v4(), "Test").unwrap();
    mission.submit().unwrap();
    mission.activate().unwrap();
    mission
}

/// At most 3 steps per wake-up, and at least 60 seconds of sleep.
fn engine(script: impl IntoIterator<Item = Decision>) -> Engine {
    Engine::new(active_mission(), Script(script.into_iter().collect()))
        .unwrap()
        .with_skill(SAFE)
        .unwrap()
        .with_skill(SENSITIVE)
        .unwrap()
        .with_limits(Limits {
            max_steps: 3,
            min_sleep: Duration::from_secs(60),
            ..Limits::default()
        })
}

fn use_skill(skill: &str, input: &str) -> Decision {
    Decision::UseSkill {
        skill: skill.into(),
        input: input.into(),
    }
}

fn complete() -> Decision {
    Decision::Complete {
        summary: "done".into(),
    }
}

fn succeeded(skill: &str, input: &str) -> Event {
    Event::SkillSucceeded {
        skill: skill.into(),
        input: input.into(),
        output: input.into(),
    }
}

fn failed(skill: &str, input: &str, error: &str) -> Event {
    Event::SkillFailed {
        skill: skill.into(),
        input: input.into(),
        error: error.into(),
    }
}

fn events(engine: &Engine) -> Vec<Event> {
    engine.journal().iter().map(|e| e.event.clone()).collect()
}

#[test]
fn wakes_up_acts_sleeps_and_completes() {
    let mut engine = engine([
        use_skill("safe", "one"),
        Decision::SleepUntil(at(1000)),
        use_skill("safe", "two"),
        complete(),
    ]);
    let sleeping = State::Sleeping { until: at(1000) };

    assert_eq!(engine.tick(at(0)), sleeping);
    assert_eq!(engine.tick(at(999)), sleeping);
    assert_eq!(engine.journal().len(), 2, "must not act while sleeping");

    let over = State::Inactive(MissionStatus::Completed);
    assert_eq!(engine.tick(at(1000)), over);
    assert_eq!(engine.tick(at(5000)), over);
    assert_eq!(engine.journal()[2].at, at(1000));
    assert_eq!(
        events(&engine),
        [
            succeeded("safe", "one"),
            Event::Slept { until: at(1000) },
            succeeded("safe", "two"),
            Event::Completed {
                summary: "done".into()
            },
        ]
    );
}

#[test]
fn brain_sees_mission_skills_and_previous_results() {
    struct Checker;
    impl Brain for Checker {
        fn decide(&mut self, context: &Context<'_>) -> Result<Decision, BoxError> {
            assert_eq!(context.now, at(5));
            assert_eq!(context.mission.objective(), "Test");
            assert_eq!(context.skills.len(), 1);
            assert_eq!(context.skills[0].name, "safe");
            Ok(match context.journal {
                [] => use_skill("safe", "hello"),
                [entry] if entry.event == succeeded("safe", "hello") => complete(),
                other => panic!("unexpected journal: {other:?}"),
            })
        }
    }

    let mut engine = Engine::new(active_mission(), Checker)
        .unwrap()
        .with_skill(SAFE)
        .unwrap();
    assert_eq!(
        engine.tick(at(5)),
        State::Inactive(MissionStatus::Completed)
    );
}

#[test]
fn failed_and_unknown_skills_do_not_stop_the_agent() {
    let mut engine = engine([
        use_skill("safe", "fail"),
        use_skill("missing", "x"),
        complete(),
    ]);

    engine.tick(at(0));
    assert_eq!(
        events(&engine)[..2],
        [
            failed("safe", "fail", "echo failed"),
            failed("missing", "x", "unknown skill"),
        ]
    );
    assert_eq!(engine.mission().status(), MissionStatus::Completed);
}

#[test]
fn sensitive_skill_only_runs_once_approved() {
    let mut engine = engine([use_skill("sensitive", "x"), complete()]);
    let waiting = State::AwaitingApproval {
        skill: "sensitive".into(),
        input: "x".into(),
    };

    assert_eq!(engine.tick(at(0)), waiting);
    assert_eq!(engine.tick(at(9999)), waiting);
    assert_eq!(engine.journal().len(), 1, "must not run before approval");

    engine.approve(at(10_000)).unwrap();
    assert_eq!(events(&engine)[2], succeeded("sensitive", "x"));
    assert_eq!(engine.state(), State::Ready);
    assert_eq!(
        engine.approve(at(10_000)),
        Err(EngineError::NoPendingApproval),
        "an approval is only valid once"
    );
}

#[test]
fn sensitive_skill_runs_at_once_with_an_input_approved_before() {
    let mut engine = engine([
        use_skill("sensitive", "approved before"),
        use_skill("sensitive", "x"),
    ]);
    let state = engine.tick(at(0));
    assert!(matches!(state, State::AwaitingApproval { input, .. } if input == "x"));
    assert_eq!(
        events(&engine)[0],
        succeeded("sensitive", "approved before")
    );
}

#[test]
fn denied_skill_never_runs() {
    let mut engine = engine([use_skill("sensitive", "x"), complete()]);

    engine.tick(at(0));
    engine.deny(at(1), "too risky").unwrap();
    engine.tick(at(2));

    assert_eq!(
        events(&engine)[1..],
        [
            Event::ApprovalDenied {
                skill: "sensitive".into(),
                input: "x".into(),
                reason: "too risky".into(),
            },
            Event::Completed {
                summary: "done".into()
            },
        ]
    );
}

#[test]
fn question_waits_for_its_answer() {
    let question = "Which folder?".to_string();
    let mut engine = engine([
        Decision::AskHuman {
            question: question.clone(),
        },
        complete(),
    ]);
    let waiting = State::AwaitingAnswer {
        question: question.clone(),
    };

    assert_eq!(engine.tick(at(0)), waiting);
    assert_eq!(engine.tick(at(9999)), waiting);

    engine.answer(at(10_000), "Archive").unwrap();
    assert_eq!(
        events(&engine)[1],
        Event::HumanAnswered {
            question,
            answer: "Archive".into()
        }
    );
    assert_eq!(
        engine.tick(at(10_000)),
        State::Inactive(MissionStatus::Completed)
    );
}

#[test]
fn human_input_is_refused_when_nothing_is_pending() {
    let mut engine = engine([]);
    let no_approval = Err(EngineError::NoPendingApproval);

    assert_eq!(engine.approve(at(0)), no_approval);
    assert_eq!(engine.deny(at(0), "no"), no_approval);
    assert_eq!(
        engine.answer(at(0), "yes"),
        Err(EngineError::NoPendingQuestion)
    );
    assert!(engine.journal().is_empty());
}

#[test]
fn runaway_agent_is_put_to_sleep() {
    let mut engine = engine((0..10).map(|_| use_skill("safe", "again")));

    assert_eq!(engine.tick(at(0)), State::Sleeping { until: at(60) });
    let again = succeeded("safe", "again");
    assert_eq!(
        events(&engine),
        [
            again.clone(),
            again.clone(),
            again,
            Event::StepLimitReached,
            Event::Slept { until: at(60) },
        ]
    );
}

#[test]
fn sleep_is_never_shorter_than_the_minimum() {
    for requested in [at(0), at(100), at(110)] {
        let mut engine = engine([Decision::SleepUntil(requested)]);
        assert_eq!(engine.tick(at(100)), State::Sleeping { until: at(160) });
    }
}

#[test]
fn brain_failure_is_logged_and_retried_later() {
    let mut engine = engine([]);

    assert_eq!(engine.tick(at(0)), State::Sleeping { until: at(60) });
    assert_eq!(engine.tick(at(60)), State::Sleeping { until: at(120) });
    assert_eq!(
        events(&engine)[0],
        Event::BrainFailed {
            error: "script is over".into()
        }
    );
}

#[test]
fn paused_mission_does_nothing_and_keeps_its_pending_approval() {
    let mut engine = engine([use_skill("sensitive", "x")]);
    let waiting = engine.tick(at(0));

    engine.pause().unwrap();
    assert_eq!(engine.tick(at(1)), State::Inactive(MissionStatus::Paused));
    assert_eq!(engine.approve(at(1)), Err(EngineError::NoPendingApproval));

    engine.resume().unwrap();
    assert_eq!(engine.state(), waiting);
    engine.approve(at(2)).unwrap();
}

#[test]
fn cancelled_mission_never_acts_again() {
    let mut engine = engine([use_skill("safe", "x")]);

    engine.cancel().unwrap();
    assert_eq!(
        engine.tick(at(0)),
        State::Inactive(MissionStatus::Cancelled)
    );
    assert!(engine.journal().is_empty());
}

#[test]
fn creation_checks_mission_status_and_skill_names() {
    let draft = Mission::new(Uuid::new_v4(), "Test").unwrap();
    assert_eq!(
        Engine::new(draft, Script(VecDeque::new())).err(),
        Some(EngineError::MissionNotActive(MissionStatus::Draft))
    );
    assert_eq!(
        engine([]).with_skill(SAFE).err(),
        Some(EngineError::DuplicateSkill("safe".into()))
    );
}

fn save_note(title: &str, text: &str) -> Decision {
    Decision::SaveNote {
        title: title.into(),
        text: text.into(),
    }
}

#[test]
fn agent_manages_its_own_notes_only() {
    let mut engine = engine([
        save_note("tone", "rude"),
        save_note("done", "monday"),
        Decision::DeleteNote {
            title: "done".into(),
        },
    ]);
    engine.save_note(at(0), "tone", "polite").unwrap();
    // Not logged: what waits for a reply must stay the last entry.
    assert!(engine.journal().is_empty());

    engine.tick(at(0));
    let events = events(&engine);
    assert!(
        matches!(&events[0], Event::NoteRejected { title, .. } if title == "tone"),
        "{events:?}"
    );
    assert_eq!(
        events[1..3],
        [
            Event::NoteSaved {
                title: "done".into(),
                text: "monday".into()
            },
            Event::NoteDeleted {
                title: "done".into()
            },
        ]
    );
    let notes: Vec<_> = engine.memory().iter().collect();
    assert_eq!(notes.len(), 1);
    assert_eq!(
        (notes[0].0, notes[0].1.author, notes[0].1.text.as_str()),
        ("tone", NoteAuthor::Human, "polite")
    );
}

/// Completes with the notes it is given.
struct ReadNotes;

impl Brain for ReadNotes {
    fn decide(&mut self, context: &Context<'_>) -> Result<Decision, BoxError> {
        Ok(Decision::Complete {
            summary: context.memory.iter().map(|(_, note)| &*note.text).collect(),
        })
    }
}

#[test]
fn brain_is_given_the_notes() {
    let mut engine = Engine::new(active_mission(), ReadNotes).unwrap();
    engine.save_note(at(0), "a", "remember this").unwrap();
    engine.save_note(at(0), "b", "not this").unwrap();
    engine.delete_note("b").unwrap();
    engine.tick(at(0));
    assert_eq!(
        events(&engine),
        [Event::Completed {
            summary: "remember this".into()
        }]
    );
}

fn say(text: &str) -> Decision {
    Decision::Say {
        text: text.into(),
        channel: Channel::Private,
    }
}

fn agent_said(text: &str) -> Event {
    Event::AgentSaid {
        text: text.into(),
        channel: Channel::Private,
    }
}

fn human_said(text: &str) -> Event {
    Event::HumanSaid {
        text: text.into(),
        channel: Channel::Private,
    }
}

#[test]
fn message_wakes_up_the_agent() {
    let sleep = || Decision::SleepUntil(at(3600));
    let mut engine = engine([sleep(), say("Hello"), sleep()]);
    engine.tick(at(0));

    engine.say(at(10), Channel::Private, "Hi").unwrap();
    assert_eq!(engine.state(), State::Ready);
    engine.tick(at(10));
    assert_eq!(engine.state(), State::Sleeping { until: at(3600) });
    assert_eq!(
        events(&engine)[1..3],
        [human_said("Hi"), agent_said("Hello")]
    );
}

#[test]
fn followed_signals_wake_up_the_agent() {
    let follow = |names: &[&str]| Decision::Follow {
        signals: names.iter().map(|name| (*name).into()).collect(),
    };
    let followed = |name: &str| Event::Followed {
        signals: vec![name.into()],
    };
    let signaled = |text: &str| Event::Signaled {
        signal: "mail".into(),
        text: text.into(),
    };
    let sleep = || Decision::SleepUntil(at(3600));
    let sleeping = State::Sleeping { until: at(3600) };
    let mut engine = engine([
        follow(&["mail", "unknown"]),
        sleep(),
        use_skill("sensitive", "x"),
        sleep(),
        follow(&[]),
        sleep(),
    ])
    .with_signals(|_| {
        ["mail", "other"]
            .map(|name| SignalInfo {
                name: name.into(),
                description: String::new(),
            })
            .into()
    });
    engine.signal(at(0), "mail", "too early");
    assert!(events(&engine).is_empty());
    assert_eq!(engine.tick(at(0)), sleeping);
    assert_eq!(events(&engine)[0], followed("mail"));

    engine.signal(at(1), "other", "x");
    assert_eq!(engine.state(), sleeping);
    engine.pause().unwrap();
    engine.signal(at(1), "mail", "paused");
    engine.resume().unwrap();
    assert_eq!(engine.state(), sleeping);

    engine.signal(at(2), "mail", "first");
    assert_eq!(engine.state(), State::Ready);
    assert_eq!(events(&engine).last(), Some(&signaled("first")));
    // It waits for the human, and reads it afterwards.
    let waiting = engine.tick(at(2));
    engine.signal(at(3), "mail", "second");
    assert_eq!(engine.state(), waiting);
    assert_eq!(events(&engine).last(), Some(&signaled("second")));
    engine.deny(at(3), "").unwrap();
    assert_eq!(engine.tick(at(3)), sleeping);

    // It follows nothing anymore.
    engine.signal(at(4), "mail", "third");
    engine.tick(at(4));
    let count = engine.journal().len();
    engine.signal(at(5), "mail", "fourth");
    assert_eq!(engine.journal().len(), count);
    assert_eq!(engine.state(), sleeping);
}

#[test]
fn signals_do_not_go_beyond_the_budget() {
    let mut engine = engine([
        Decision::Follow {
            signals: vec!["mail".into()],
        },
        complete(),
    ])
    .with_signals(|_| {
        vec![SignalInfo {
            name: "mail".into(),
            description: String::new(),
        }]
    })
    .with_limits(Limits {
        max_steps: 1,
        ..Limits::default()
    });
    engine.tick(at(0));
    let mut engine = engine.with_budget(|_, now| (now < at(1000)).then_some(at(1000)));
    let stopped = State::Sleeping { until: at(1000) };
    assert_eq!(engine.tick(at(60)), stopped);
    engine.signal(at(61), "mail", "x");
    assert_eq!(engine.state(), stopped);
    assert_eq!(
        engine.tick(at(1000)),
        State::Inactive(MissionStatus::Completed)
    );
}

#[test]
fn message_replaces_the_answer_to_a_question() {
    let question = || Decision::AskHuman {
        question: "Why?".into(),
    };
    let mut engine = engine([question(), complete()]);
    engine.tick(at(0));
    engine.say(at(1), Channel::Private, "Forget it").unwrap();
    assert_eq!(engine.pending_request(), None);
    assert_eq!(
        engine.answer(at(1), "Because"),
        Err(EngineError::NoPendingQuestion)
    );
    engine.tick(at(1));
    assert_eq!(engine.state(), State::Inactive(MissionStatus::Completed));
}

#[test]
fn message_never_approves() {
    let mut engine = engine([use_skill("sensitive", "a"), complete()]);
    engine.tick(at(0));
    assert_eq!(engine.pending_request(), Some(0));

    engine
        .say(at(1), Channel::Private, "Yes, I approve")
        .unwrap();
    assert!(matches!(engine.tick(at(1)), State::AwaitingApproval { .. }));
    // Still the same request, although it is no longer the last entry.
    assert_eq!(engine.pending_request(), Some(0));
    assert_eq!(events(&engine).len(), 2);

    engine.approve(at(2)).unwrap();
    assert!(events(&engine).contains(&succeeded("sensitive", "a")));
}

#[test]
fn message_to_a_paused_agent_is_read_once_resumed() {
    let mut engine = engine([Decision::SleepUntil(at(3600)), complete()]);
    engine.tick(at(0));
    engine.pause().unwrap();
    engine.say(at(1), Channel::Private, "Hi").unwrap();
    assert_eq!(engine.tick(at(1)), State::Inactive(MissionStatus::Paused));
    engine.resume().unwrap();
    engine.tick(at(2));
    assert_eq!(engine.state(), State::Inactive(MissionStatus::Completed));
}

#[test]
fn invalid_messages_are_refused() {
    let mut engine = engine([complete()]);
    for text in ["", " \n", &"é".repeat(MAX_MESSAGE + 1)] {
        assert_eq!(
            engine.say(at(0), Channel::Private, text),
            Err(EngineError::InvalidMessage)
        );
    }
    engine
        .say(at(0), Channel::Private, "é".repeat(MAX_MESSAGE))
        .unwrap();
    engine.tick(at(0));
    assert_eq!(
        engine.say(at(1), Channel::Private, "Hi"),
        Err(EngineError::MissionOver(MissionStatus::Completed))
    );
}

#[test]
fn talkative_agent_is_put_to_sleep() {
    let mut engine = engine([say("1"), say("2"), say("3"), say("4")]);
    engine.tick(at(0));
    assert_eq!(engine.state(), State::Sleeping { until: at(60) });
}

#[test]
fn idle_agent_only_wakes_up_for_a_message() {
    let mut engine = engine([Decision::Wait, complete()]);
    assert_eq!(engine.tick(at(0)), State::Idle);
    assert_eq!(engine.tick(at(1_000_000_000)), State::Idle);
    assert_eq!(events(&engine), [Event::Idled]);

    engine.say(at(1), Channel::General, "Hi").unwrap();
    engine.tick(at(1));
    assert_eq!(engine.state(), State::Inactive(MissionStatus::Completed));
}

#[test]
fn conversation_never_ends() {
    let conversation = Mission::conversation(Uuid::new_v4(), "Help").unwrap();
    let script = Script([complete(), Decision::Wait].into());
    let mut engine = Engine::new(conversation, script).unwrap();
    engine.tick(at(0));
    assert!(matches!(events(&engine)[0], Event::BrainFailed { .. }));
    assert_eq!(engine.tick(at(60)), State::Idle);

    assert!(engine.cancel().is_err());
    engine.pause().unwrap();
    engine.resume().unwrap();
    assert_eq!(engine.state(), State::Idle);
}

#[test]
fn failures_are_retried_sooner_than_the_shortest_sleep() {
    let mut engine = engine([]).with_limits(Limits {
        min_sleep: Duration::from_secs(900),
        ..Limits::default()
    });
    assert_eq!(engine.tick(at(0)), State::Sleeping { until: at(60) });
}

#[test]
fn nothing_is_decided_without_budget() {
    let mission = active_mission();
    let ada = mission.colleague_id().unwrap();
    let script = Script([use_skill("safe", "one"), complete()].into());
    let engine = Engine::new(mission, script).unwrap();
    let mut engine = engine
        .with_skill(SAFE)
        .unwrap()
        .with_budget(move |id, now| {
            assert_eq!(id, ada);
            (now < at(1000)).then_some(at(1000))
        });
    let stopped = State::Sleeping { until: at(1000) };
    let out_of_budget = Event::OutOfBudget { until: at(1000) };
    assert_eq!(engine.tick(at(0)), stopped);
    assert_eq!(engine.tick(at(1)), stopped);
    assert_eq!(events(&engine), std::slice::from_ref(&out_of_budget));

    // The human is told again, rather than ignored.
    engine.say(at(2), Channel::Private, "Hello?").unwrap();
    assert_eq!(engine.tick(at(2)), stopped);
    assert_eq!(events(&engine).last(), Some(&out_of_budget));

    // Only those that were stopped by it.
    engine.reconsider_budget();
    assert_eq!(engine.state(), State::Ready);
    assert_eq!(engine.tick(at(3)), stopped);
    assert_eq!(
        engine.tick(at(1000)),
        State::Inactive(MissionStatus::Completed)
    );
}

#[test]
fn budget_does_not_wake_up_those_who_sleep() {
    let mut engine = engine([Decision::SleepUntil(at(1000))]);
    let sleeping = State::Sleeping { until: at(1000) };
    assert_eq!(engine.tick(at(0)), sleeping);
    engine.reconsider_budget();
    assert_eq!(engine.state(), sleeping);
}

fn plan(steps: &[&str]) -> Decision {
    Decision::PlanSprint {
        steps: steps.iter().map(|step| (*step).to_owned()).collect(),
    }
}

/// The steps of the last sprint: `x` once done, `!` if given up.
fn progress(engine: &Engine) -> String {
    let mut events = engine.journal().iter().rev().map(|entry| &entry.event);
    let sprint = events.find_map(|event| match event {
        Event::SprintChanged { sprint } => Some(sprint),
        _ => None,
    });
    let steps = sprint
        .unwrap()
        .steps()
        .iter()
        .map(|step| match step.status {
            StepStatus::Pending => '.',
            StepStatus::Active => '>',
            StepStatus::Done => 'x',
            StepStatus::Stopped => '!',
        });
    steps.collect()
}

#[test]
fn sprint_has_more_time_and_what_follows_it_too() {
    let mut script = vec![use_skill("safe", "before"), plan(&["Read", "Write"])];
    script.extend((0..5).map(|_| use_skill("safe", "read")));
    script.push(Decision::FinishStep);
    script.extend((0..5).map(|_| use_skill("safe", "write")));
    script.push(Decision::FinishStep);
    script.push(complete());
    let mut engine = engine(script);

    let state = engine.tick(at(0));
    assert_eq!(state, State::Inactive(MissionStatus::Completed));
    assert_eq!((progress(&engine).as_str(), engine.sprint()), ("xx", None));
}

#[test]
fn endless_sprint_is_stopped() {
    let limits = Limits {
        max_sprint_steps: 5,
        ..Limits::default()
    };
    let script = std::iter::once(plan(&["Read", "Write"]))
        .chain((0..20).map(|_| use_skill("safe", "again")));
    let mut engine = engine(script).with_limits(limits);

    assert_eq!(engine.tick(at(0)), State::Sleeping { until: at(60) });
    assert_eq!(engine.journal().len(), 1 + 5 + 3);
    assert_eq!((progress(&engine).as_str(), engine.sprint()), ("!.", None));
}

#[test]
fn mission_ends_with_its_last_step_only() {
    let mut on_time = engine([plan(&["a", "b"]), Decision::FinishStep, complete()]);
    on_time.tick(at(0));
    assert_eq!(progress(&on_time), "xx");
    let mut early = engine([plan(&["a", "b"]), complete()]);
    early.tick(at(0));
    assert_eq!(progress(&early), "!.");
}

#[test]
fn sprint_goes_on_after_a_restart_and_a_change_of_plan() {
    let script = [
        plan(&["a", "b"]),
        Decision::FinishStep,
        Decision::SleepUntil(at(100)),
    ];
    let mut before = engine(script);
    before.tick(at(0));

    let script = Script([plan(&["c", "d"]), Decision::StopSprint, complete()].into());
    let mut engine = Engine::restore(before.snapshot(), script);
    assert_eq!(engine.sprint().unwrap().current(), Some(1));
    engine.tick(at(100));
    assert_eq!(progress(&engine), "x!.");
}

#[test]
fn step_without_sprint_is_a_failure() {
    for decision in [Decision::FinishStep, Decision::StopSprint, plan(&[])] {
        let mut engine = engine([decision]);
        assert_eq!(engine.tick(at(0)), State::Sleeping { until: at(60) });
        assert!(matches!(
            engine.journal()[0].event,
            Event::BrainFailed { .. }
        ));
    }
}

fn open(name: &str) -> Decision {
    Decision::OpenProject { name: name.into() }
}

/// Finds one of these projects, or creates it.
fn find_among(known: Vec<Project>) -> impl Fn(&str) -> Result<Project, BoxError> {
    move |name| {
        let known = known.iter().find(|project| project.is_named(name));
        Ok(known.map_or_else(|| Project::new(name), |known| Ok(known.clone()))?)
    }
}

/// What is written in the history of the projects, without their ids.
fn history(engine: &Engine) -> Vec<Action> {
    let traces = project::trace(engine.mission(), engine.journal(), 0);
    traces.into_iter().map(|trace| trace.action).collect()
}

fn requested(text: &str) -> Action {
    Action::Requested { text: text.into() }
}

fn used(input: &str) -> Action {
    Action::Used {
        skill: "safe".into(),
        input: input.into(),
    }
}

#[test]
fn history_tells_what_is_done_in_a_project_only() {
    let mission = Mission::conversation(Uuid::new_v4(), "Help").unwrap();
    let report = Project::new("Report").unwrap();
    let (listed, known) = (report.clone(), report.clone());
    let script = [
        use_skill("safe", "before"),
        open("Report"),
        plan(&["Read", "Write"]),
        use_skill("safe", "a.csv\nlong content"),
        Decision::FinishStep,
        use_skill("safe", "fail"),
        Decision::NoteProject {
            text: " In euros ".into(),
        },
        Decision::Wait,
        use_skill("safe", "secret"),
        Decision::Wait,
        open("Report"),
        Decision::Wait,
    ];
    let mut engine = Engine::new(mission, Script(script.into()))
        .unwrap()
        .with_skill(SAFE)
        .unwrap()
        .with_projects(
            move || vec![listed.clone()],
            move |_| {
                Some(OpenProject {
                    project: report.clone(),
                    folder: None,
                    resources: Vec::new(),
                    history: Vec::new(),
                    omitted: 0,
                })
            },
            find_among(vec![known]),
        );
    let mut say = |text: &str| {
        engine.say(at(0), Channel::Private, text).unwrap();
        engine.tick(at(0));
        (history(&engine), engine.project())
    };

    let steps = vec!["Read".to_owned(), "Write".to_owned()];
    let first = [
        requested("Make it"),
        Action::Joined,
        Action::Planned { steps },
        used("a.csv …"),
        Action::StepFinished {
            title: "Read".into(),
        },
        Action::Failed {
            skill: "safe".into(),
            input: "fail".into(),
            error: "echo failed".into(),
        },
        Action::Noted {
            text: "In euros".into(),
        },
    ];
    assert_eq!(say("Make it"), (first.to_vec(), None));
    // What the human says next may be about something else.
    assert_eq!(say("Something private"), (first.to_vec(), None));
    let (last, _) = say("Change the title");
    assert_eq!(last[..7], first);
    assert_eq!(last[7..], [requested("Change the title")]);
}

#[test]
fn projects_are_referred_to_by_name() {
    let projects = ["Report", "Report 2027", "Menu"].map(|name| Project::new(name).unwrap());
    let referred = |text: &str| -> Vec<String> {
        let found = project::referred(text, &projects).into_iter();
        found.map(|project| project.name.clone()).collect()
    };
    assert_eq!(referred("Go on with /report, please"), ["Report"]);
    assert_eq!(
        referred("/Report 2027 and /Menu, then /menu"),
        ["Report 2027", "Menu"]
    );
    for text in [
        "Report",
        "/Reports",
        "projets/report",
        "http://menu",
        "/menu/a.md",
    ] {
        assert!(referred(text).is_empty(), "{text}");
    }
}

#[test]
fn the_project_that_the_human_refers_to_is_opened() {
    let mission = Mission::conversation(Uuid::new_v4(), "Help").unwrap();
    let projects = ["Report", "Menu"].map(|name| Project::new(name).unwrap());
    let ids = projects.each_ref().map(|project| project.id);
    let mut engine = Engine::new(mission, Script([Decision::Wait].into()))
        .unwrap()
        .with_projects(move || projects.to_vec(), |_| None, find_among(Vec::new()));
    let mut say = |text: &str| {
        engine.say(at(0), Channel::Private, text).unwrap();
        engine.project()
    };
    assert_eq!(say("Hello"), None);
    // The agent has to choose.
    assert_eq!(say("Is /Menu like /Report?"), None);
    assert_eq!(say("Go on with /menu"), Some(ids[1]));
    assert_eq!(
        history(&engine),
        [requested("Go on with /menu"), Action::Joined]
    );
}

#[test]
fn known_projects_are_joined_whatever_the_case() {
    let known = Project::new("Report").unwrap();
    let mut engine = engine([open(" report "), open("Other")])
        // Not listed: it was created meanwhile.
        .with_projects(Vec::new, |_| None, find_among(vec![known.clone()]));
    engine.tick(at(0));
    let opened: Vec<_> = engine
        .journal()
        .iter()
        .filter_map(|entry| match &entry.event {
            Event::ProjectOpened { project } => Some(project),
            _ => None,
        })
        .collect();
    assert_eq!(opened[0], &known);
    assert_eq!(opened[1].name, "Other");
    // A mission stays in it when it sleeps.
    assert_eq!(engine.project(), Some(opened[1].id));
    // It has no human words: its objective tells what is asked.
    assert_eq!(history(&engine)[0], requested("Test"));
}

#[test]
fn projects_need_a_name_and_notes_need_a_project() {
    let note = |text: &str| Decision::NoteProject { text: text.into() };
    for decision in [open(" "), open("a\nb"), open(&"a".repeat(81)), note("lost")] {
        let mut engine = engine([decision]);
        assert_eq!(engine.tick(at(0)), State::Sleeping { until: at(60) });
        assert!(matches!(
            engine.journal()[0].event,
            Event::BrainFailed { .. }
        ));
    }
}

/// Knows the project "Report", where a.csv was read, and reviews with this script.
struct Author(Vec<Decision>, Vec<Result<ReviewDecision, BoxError>>);

impl Brain for Author {
    fn decide(&mut self, context: &Context<'_>) -> Result<Decision, BoxError> {
        match (self.0.is_empty(), context.reviews_left) {
            (true, _) => Ok(Decision::Wait),
            _ => Ok(self.0.remove(0)),
        }
    }

    fn review(&mut self, dossier: &Dossier<'_>) -> Result<ReviewDecision, BoxError> {
        assert_eq!(dossier.requests, ["Make it"]);
        assert_eq!(dossier.documents[0].path, "a.pdf");
        // Neither what the author made, nor what it wrote.
        let sources: Vec<_> = dossier.sources.iter().map(|s| s.input.as_str()).collect();
        assert_eq!(sources, ["a.csv"]);
        assert_eq!(dossier.sources[0].content.as_deref(), Some("text"));
        assert!(!format!("{dossier:?}").contains("secret"));
        self.1.remove(0)
    }
}

struct Look;

impl Skill for Look {
    fn name(&self) -> &str {
        "look"
    }

    fn description(&self) -> &str {
        "Reads."
    }

    fn requires_approval(&self) -> bool {
        false
    }

    fn is_read_only(&self) -> bool {
        true
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        Ok(format!("content of {input}"))
    }
}

fn review(files: &[&str]) -> Decision {
    Decision::RequestReview {
        files: files.iter().map(|&path| path.into()).collect(),
    }
}

fn conclude(problems: &[&str]) -> Result<ReviewDecision, BoxError> {
    let findings = problems.iter().map(|&problem| Finding {
        quote: "q".into(),
        problem: problem.into(),
        evidence: "e".into(),
    });
    Ok(ReviewDecision::Conclude {
        checks: vec!["total".into()],
        findings: findings.collect(),
    })
}

fn read(skill: &str) -> Result<ReviewDecision, BoxError> {
    Ok(ReviewDecision::Read {
        skill: skill.into(),
        input: "b.csv".into(),
    })
}

/// Lets it work after a message, and returns what happened about reviews.
fn reviewed(
    decisions: Vec<Decision>,
    reviews: Vec<Result<ReviewDecision, BoxError>>,
) -> Vec<String> {
    let mission = Mission::conversation(Uuid::new_v4(), "Help").unwrap();
    let project = Project::new("Report").unwrap();
    let activity = |action| Activity {
        at: at(0),
        mission: mission.id(),
        author: None,
        action,
    };
    let look = |input: &str| Action::Used {
        skill: "look".into(),
        input: input.into(),
    };
    let history = vec![
        activity(requested("Make it")),
        activity(look("a.csv")),
        activity(used("draft.typ …")),
        activity(look("draft.typ")),
        activity(Action::Noted {
            text: "secret".into(),
        }),
        activity(look("a.pdf")),
    ];
    let open = OpenProject {
        project,
        folder: None,
        resources: Vec::new(),
        history: history.clone(),
        omitted: 0,
    };
    let mut script = vec![Decision::OpenProject {
        name: "Report".into(),
    }];
    script.extend(decisions);
    let mut engine = Engine::new(mission, Author(script, reviews))
        .unwrap()
        .with_skill(SAFE)
        .unwrap()
        .with_skill(Look)
        .unwrap()
        .with_projects(
            Vec::new,
            move |_| Some(open.clone()),
            find_among(Vec::new()),
        )
        .with_reviews(
            move |_| history.clone(),
            |path| match path {
                "lost.pdf" => Err("it does not exist".into()),
                path => Ok(Document {
                    path: path.into(),
                    text: "text".into(),
                    ..Document::default()
                }),
            },
            |_, path| {
                Ok(Document {
                    path: path.into(),
                    text: "text".into(),
                    ..Document::default()
                })
            },
        );
    engine.say(at(0), Channel::Private, "Make it").unwrap();
    for minute in 0..5 {
        engine.tick(at(minute * 60));
    }
    let events = engine.journal().iter().map(|entry| &entry.event);
    events
        .filter_map(|event| match event {
            Event::ReviewStarted { files } => Some(format!("start {}", files.join(" "))),
            Event::ReviewerRead { output, .. } => Some(format!("read {output}")),
            Event::Reviewed { findings, .. } => Some(format!("found {}", findings.len())),
            Event::ReviewStopped { reason } => Some(format!("stop {reason}")),
            Event::BrainFailed { error } => Some(format!("failed {error}")),
            _ => None,
        })
        .collect()
}

#[test]
fn reviewer_reads_then_tells_what_is_wrong() {
    let events = reviewed(
        vec![review(&[" a.pdf "]), review(&["a.pdf"]), review(&["a.pdf"])],
        vec![
            read("look"),
            read("safe"),
            conclude(&["false"]),
            conclude(&[]),
        ],
    );
    let expected = [
        "start a.pdf",
        "read content of b.csv",
        "read error: unknown skill",
        "found 1",
        "start a.pdf",
        "found 0",
        // Not for ever.
        "failed there were already 2 reviews",
    ];
    assert_eq!(events, expected);
}

#[test]
fn reviews_that_cannot_be_done_do_not_block_the_author() {
    assert_eq!(
        reviewed(vec![review(&["lost.pdf"])], vec![]),
        ["stop lost.pdf: it does not exist"]
    );
    let endless = (0..8).map(|_| read("look")).collect();
    let events = reviewed(vec![review(&["a.pdf"])], endless);
    assert_eq!(events.len(), 8);
    assert!(events[7].starts_with("stop the reviewer read too much"));
    let failing = (0..3).map(|_| Err("offline".into())).collect();
    assert_eq!(
        reviewed(vec![review(&["a.pdf"])], failing),
        [
            "start a.pdf",
            "failed offline",
            "failed offline",
            "stop offline"
        ]
    );
    let many = ["a.pdf"; 6];
    assert_eq!(reviewed(vec![review(&many)], vec![]).len(), 1);
}

#[test]
fn tools_come_and_go() {
    struct Tool(&'static str);
    impl Skill for Tool {
        fn name(&self) -> &str {
            self.0
        }

        fn description(&self) -> &str {
            ""
        }

        fn requires_approval(&self) -> bool {
            true
        }

        fn run(&mut self, input: &str) -> Result<String, BoxError> {
            Ok(input.into())
        }
    }

    let is_there = Arc::new(AtomicBool::new(true));
    let known = Arc::clone(&is_there);
    let mut engine = engine([use_skill("tool", "a"), use_skill("tool", "b"), complete()])
        .with_tools(move |_| {
            let mut tools: Vec<Box<dyn Skill>> = vec![Box::new(Tool("sensitive"))];
            if known.load(Ordering::Relaxed) {
                tools.push(Box::new(Tool("tool")));
            }
            tools
        });
    engine.tick(at(0));
    engine.approve(at(1)).unwrap();
    engine.tick(at(1));
    let last = |engine: &Engine| events(engine).last().cloned().unwrap();
    assert!(matches!(last(&engine), Event::ApprovalRequested { input, .. } if input == "b"));
    // The human removes it before approving.
    is_there.store(false, Ordering::Relaxed);
    engine.approve(at(2)).unwrap();
    assert!(matches!(last(&engine), Event::SkillFailed { .. }));
    engine.tick(at(2));
    assert_eq!(engine.state(), State::Inactive(MissionStatus::Completed));
}

fn conversation(script: impl IntoIterator<Item = Decision>) -> Engine {
    let mission = Mission::conversation(Uuid::new_v4(), "Help").unwrap();
    let script = Script(script.into_iter().collect());
    let limits = Limits {
        max_steps: 3,
        ..Limits::default()
    };
    let engine = Engine::new(mission, script).unwrap().with_limits(limits);
    engine.with_skill(SAFE).unwrap().with_skill(READ).unwrap()
}

/// Can be used in a round.
struct Read;
const READ: Read = Read;

impl Skill for Read {
    fn name(&self) -> &str {
        "read"
    }

    fn description(&self) -> &str {
        "Reads."
    }

    fn requires_approval(&self) -> bool {
        true
    }

    fn is_approved(&self, input: &str) -> bool {
        input == "known"
    }

    fn is_read_only(&self) -> bool {
        true
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        Ok(input.into())
    }
}

fn promise(title: &str, start: u64, due: u64) -> Decision {
    Decision::Promise {
        title: title.into(),
        start: at(start),
        due: at(due),
    }
}

const DAY: u64 = 24 * 3600;

#[test]
fn promises_wake_up_the_agent_until_they_end() {
    let mut engine = conversation([
        promise(" Report ", 1000, 2000),
        Decision::Wait,
        Decision::SleepUntil(at(9 * DAY)),
        Decision::Wait,
        promise("Report", 5 * DAY, 4 * DAY),
        Decision::Wait,
        Decision::EndPromise {
            title: "Report".into(),
            is_kept: true,
        },
        Decision::Wait,
    ]);
    let until = |seconds| State::Sleeping { until: at(seconds) };
    assert_eq!(engine.tick(at(0)), until(1000));
    // The human sees that it waits.
    assert_eq!(events(&engine).last(), Some(&Event::Idled));
    assert_eq!(engine.tick(at(1000)), until(2000));
    // Late: it is reminded once a day.
    assert_eq!(engine.tick(at(2000)), until(2000 + DAY));
    // It starts no later than it is due.
    assert_eq!(engine.tick(at(2000 + DAY)), until(4 * DAY));
    assert_eq!(engine.promises().len(), 1);
    assert_eq!(engine.promises()[0].title, "Report");

    let snapshot = engine.snapshot();
    let restored = Engine::restore(snapshot, Script([].into()));
    assert_eq!(restored.promises(), engine.promises());
    assert_eq!(engine.tick(at(4 * DAY)), State::Idle);
    assert!(engine.promises().is_empty());
}

#[test]
fn a_promise_is_not_late_because_of_the_shortest_sleep() {
    for rest in [Decision::Wait, Decision::SleepUntil(at(9000))] {
        let mut engine = conversation([promise("Report", 200, 300), rest]).with_limits(Limits {
            min_sleep: Duration::from_secs(900),
            ..Limits::default()
        });
        assert_eq!(engine.tick(at(0)), State::Sleeping { until: at(200) });
    }
}

#[test]
fn impossible_promises_are_refused() {
    let unknown = Decision::EndPromise {
        title: "Report".into(),
        is_kept: false,
    };
    for decision in [promise("Report", 0, 10), promise(" ", 20, 30), unknown] {
        let mut engine = conversation([decision]);
        engine.tick(at(10));
        assert!(matches!(events(&engine)[0], Event::BrainFailed { .. }));
        assert!(engine.promises().is_empty());
    }
}

#[test]
fn a_round_only_reads_and_says_one_thing() {
    let mut engine = conversation([
        Decision::SleepUntil(at(9000)),
        use_skill("read", "known"),
        use_skill("safe", "x"),
        // Even if it means to write to everyone.
        Decision::Say {
            text: "Shall I?".into(),
            channel: Channel::General,
        },
        // Asked for by the human.
        use_skill("safe", "x"),
        Decision::Wait,
        // Nothing to say.
        Decision::Wait,
        use_skill("read", "secret"),
        complete(),
    ]);
    engine.tick(at(0));
    assert!(engine.start_round(at(100)));
    assert!(!engine.start_round(at(100)), "it has already started");
    // It then sleeps as before.
    assert_eq!(engine.tick(at(100)), State::Sleeping { until: at(9000) });
    let journal = events(&engine);
    assert_eq!(journal[1], Event::RoundStarted);
    assert!(matches!(journal[2], Event::SkillSucceeded { .. }));
    assert!(matches!(journal[3], Event::SkillFailed { .. }));
    let said = Event::AgentSaid {
        text: "Shall I?".into(),
        channel: Channel::Private,
    };
    assert_eq!(journal[4], said);

    engine.say(at(200), Channel::Private, "Yes").unwrap();
    assert_eq!(engine.tick(at(200)), State::Idle);
    let journal = events(&engine);
    assert!(matches!(
        journal[journal.len() - 2],
        Event::SkillSucceeded { .. }
    ));

    assert!(engine.start_round(at(300)));
    assert_eq!(engine.tick(at(300)), State::Idle);
    // Nobody is asked to approve anything, and what is not allowed ends it.
    assert!(engine.start_round(at(400)));
    assert_eq!(engine.tick(at(400)), State::Idle);
    let journal = events(&engine);
    assert!(matches!(
        journal[journal.len() - 2],
        Event::SkillFailed { .. }
    ));
}

#[test]
fn a_round_does_not_last_nor_insist() {
    let reading = || use_skill("read", "known");
    let mut engine = conversation([Decision::Wait, reading(), reading(), reading()]);
    engine.tick(at(0));
    assert!(engine.start_round(at(1)));
    assert_eq!(engine.tick(at(1)), State::Idle);
    // The brain fails: the script is over.
    assert!(engine.start_round(at(2)));
    assert_eq!(engine.tick(at(2)), State::Idle);

    let mut mission = self::engine([Decision::SleepUntil(at(1000))]);
    mission.tick(at(0));
    assert!(!mission.start_round(at(1)), "this is not a conversation");
}

#[test]
fn a_skill_knows_that_its_request_is_dropped() {
    use std::sync::{Arc, atomic::AtomicUsize, atomic::Ordering};

    struct Write(Arc<AtomicUsize>);
    impl Skill for Write {
        fn name(&self) -> &str {
            "write"
        }

        fn description(&self) -> &str {
            "Writes."
        }

        fn requires_approval(&self) -> bool {
            true
        }

        fn abandon(&mut self, input: &str) {
            assert_eq!(input, "a");
            self.0.fetch_add(1, Ordering::Relaxed);
        }

        fn run(&mut self, input: &str) -> Result<String, BoxError> {
            Ok(input.into())
        }
    }

    type End = fn(&mut Engine);
    let ends: [(End, usize); 5] = [
        (|it| it.approve(at(1)).unwrap(), 0),
        (|it| it.deny(at(1), "no").unwrap(), 1),
        (|it| it.redefine(at(1), "Other").unwrap(), 1),
        (|it| it.pause().unwrap(), 1),
        (|it| it.cancel().unwrap(), 1),
    ];
    for (end, expected) in ends {
        let count = Arc::new(AtomicUsize::new(0));
        let write = Decision::UseSkill {
            skill: "write".into(),
            input: "a".into(),
        };
        let mut engine = engine([write])
            .with_skill(Write(Arc::clone(&count)))
            .unwrap();
        engine.tick(at(0));
        assert!(matches!(engine.state(), State::AwaitingApproval { .. }));
        end(&mut engine);
        assert_eq!(count.load(Ordering::Relaxed), expected);
    }
}

/// Same as [`Echo`], but takes minutes.
struct Slow;

impl Skill for Slow {
    fn name(&self) -> &str {
        "slow"
    }

    fn description(&self) -> &str {
        "Takes minutes."
    }

    fn requires_approval(&self) -> bool {
        true
    }

    fn is_long(&self) -> bool {
        true
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        Ok(input.into())
    }
}

#[test]
fn long_skill_is_run_after_its_approval() {
    let mut engine = engine([use_skill("slow", "x"), complete()])
        .with_skill(Slow)
        .unwrap();
    engine.tick(at(0));
    engine.approve(at(1)).unwrap();
    // This can be told to the human before it starts.
    assert!(matches!(
        events(&engine).last().unwrap(),
        Event::ApprovalGranted { .. }
    ));
    assert_eq!(engine.state(), State::Ready);
    assert!(engine.run_approved(at(1)));
    assert_eq!(*events(&engine).last().unwrap(), succeeded("slow", "x"));
    assert!(!engine.run_approved(at(1)), "it is only run once");
}
