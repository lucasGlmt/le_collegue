//! Saves engines and resumes them.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use engine::{
    BoxError, Brain, Colleague, Context, Decision, Engine, Event, Limits, Mission, MissionStatus,
    Skill, Snapshot, State,
};
use serde_json::json;
use uuid::Uuid;

/// Decides from the number of entries in the journal only, so that it behaves
/// the same once restored.
struct Script(fn(usize) -> Decision);

impl Brain for Script {
    fn decide(&mut self, context: &Context<'_>) -> Result<Decision, BoxError> {
        Ok(self.0(context.journal.len()))
    }
}

struct Send;

impl Skill for Send {
    fn name(&self) -> &str {
        "send"
    }

    fn description(&self) -> &str {
        "Sends its input."
    }

    fn requires_approval(&self) -> bool {
        true
    }

    fn run(&mut self, _input: &str) -> Result<String, BoxError> {
        Ok("sent".into())
    }
}

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn engine(script: fn(usize) -> Decision) -> Engine {
    let mut mission = Mission::new(Uuid::new_v4(), "Test").unwrap();
    mission.submit().unwrap();
    mission.activate().unwrap();
    Engine::new(mission, Script(script)).unwrap()
}

/// Saves the engine and resumes it.
fn restart(engine: Engine, script: fn(usize) -> Decision) -> Engine {
    let json = serde_json::to_string(&engine.snapshot()).unwrap();
    let snapshot: Snapshot = serde_json::from_str(&json).unwrap();
    assert_eq!(snapshot, engine.snapshot());
    Engine::restore(snapshot, Script(script))
}

fn send(_: usize) -> Decision {
    Decision::UseSkill {
        skill: "send".into(),
        input: "x".into(),
    }
}

fn sleep_then_complete(entries: usize) -> Decision {
    match entries {
        0 => Decision::SleepUntil(at(1000)),
        _ => Decision::Complete {
            summary: "done".into(),
        },
    }
}

#[test]
fn sleeping_agent_keeps_its_wake_up_time_and_journal() {
    let mut engine = engine(sleep_then_complete);
    let id = engine.mission().id();
    let sleeping = engine.tick(at(0));

    let mut engine = restart(engine, sleep_then_complete);
    assert_eq!(engine.mission().id(), id);
    assert_eq!(engine.tick(at(999)), sleeping);
    assert_eq!(
        engine.tick(at(5000)),
        State::Inactive(MissionStatus::Completed),
        "a missed wake-up must be caught up"
    );
    assert_eq!(engine.journal().len(), 2);
}

#[test]
fn pending_approval_survives_a_restart() {
    let mut engine = engine(send).with_skill(Send).unwrap();
    let waiting = engine.tick(at(0));

    let mut engine = restart(engine, send).with_skill(Send).unwrap();
    assert_eq!(engine.tick(at(1)), waiting);
    engine.approve(at(2)).unwrap();
    assert!(matches!(
        engine.journal().last().unwrap().event,
        Event::SkillSucceeded { .. }
    ));
}

#[test]
fn paused_and_finished_missions_stay_so() {
    let mut paused = engine(sleep_then_complete);
    paused.pause().unwrap();
    let mut paused = restart(paused, sleep_then_complete);
    assert_eq!(paused.tick(at(0)), State::Inactive(MissionStatus::Paused));
    paused.resume().unwrap();
    assert_eq!(paused.state(), State::Ready);

    let mut cancelled = engine(sleep_then_complete);
    cancelled.cancel().unwrap();
    let mut cancelled = restart(cancelled, sleep_then_complete);
    assert_eq!(
        cancelled.tick(at(0)),
        State::Inactive(MissionStatus::Cancelled)
    );
}

#[test]
fn draft_can_be_restored_then_started() {
    let draft = Mission::new(Uuid::new_v4(), "Test").unwrap();
    let snapshot = Snapshot::new(draft, State::Ready, Vec::new());
    let brain: Box<dyn Brain> = Box::new(Script(sleep_then_complete));
    let mut engine = Engine::restore(snapshot, brain);

    assert_eq!(engine.tick(at(0)), State::Inactive(MissionStatus::Draft));
    engine.submit().unwrap();
    engine.activate().unwrap();
    assert_eq!(engine.tick(at(0)), State::Sleeping { until: at(1000) });
}

#[test]
fn every_step_can_be_saved() {
    let mut engine = engine(|_| Decision::UseSkill {
        skill: "missing".into(),
        input: String::new(),
    })
    .with_limits(Limits {
        max_steps: 2,
        ..Limits::default()
    });

    let mut lengths = Vec::new();
    engine
        .tick_with(at(0), |engine| {
            lengths.push(engine.snapshot());
            Ok::<_, ()>(())
        })
        .unwrap();

    // Two steps, then the limit and the sleep together.
    assert_eq!(lengths.len(), 3);
    assert_eq!(lengths[2], engine.snapshot());
}

#[test]
fn agent_stops_acting_when_it_cannot_be_saved() {
    let mut engine = engine(|_| Decision::UseSkill {
        skill: "missing".into(),
        input: String::new(),
    });

    assert_eq!(
        engine.tick_with(at(0), |_| Err("disk full")),
        Err("disk full")
    );
    assert_eq!(engine.journal().len(), 1);
}

#[test]
fn invalid_missions_and_colleagues_are_rejected() {
    let mission = json!({
        "id": Uuid::nil(),
        "colleague_id": Uuid::nil(),
        "objective": " ",
        "status": "active",
    });
    assert!(serde_json::from_value::<Mission>(mission).is_err());

    let colleague = json!({ "id": Uuid::nil(), "name": "" });
    assert!(serde_json::from_value::<Colleague>(colleague).is_err());
}

/// If this fails, snapshots saved by previous versions can't be read anymore.
#[test]
fn format_is_stable() {
    let json = json!({
        "mission": {
            "id": Uuid::nil(),
            "colleague_id": Uuid::nil(),
            "objective": "Test",
            "status": "active",
        },
        "state": { "sleeping": {
            "until": { "secs_since_epoch": 60, "nanos_since_epoch": 0 },
        }},
        "journal": [{
            "at": { "secs_since_epoch": 0, "nanos_since_epoch": 0 },
            "event": { "skill_failed": { "skill": "send", "input": "x", "error": "oops" } },
        }],
        "memory": {
            "tone": {
                "author": "human",
                "text": "polite",
                "updated_at": { "secs_since_epoch": 0, "nanos_since_epoch": 0 },
            },
        },
    });

    let snapshot: Snapshot = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(serde_json::to_value(&snapshot).unwrap(), json);
}

#[test]
fn notes_survive_a_restart() {
    let mut engine = engine(sleep_then_complete);
    engine.save_note(at(5), "tone", "polite").unwrap();
    let memory = engine.memory().clone();
    assert_eq!(restart(engine, sleep_then_complete).memory(), &memory);
}

/// They were saved before notes existed.
#[test]
fn snapshot_without_notes_can_be_read() {
    let snapshot = engine(sleep_then_complete).snapshot();
    let mut json = serde_json::to_value(&snapshot).unwrap();
    json.as_object_mut().unwrap().remove("memory").unwrap();
    assert_eq!(serde_json::from_value::<Snapshot>(json).unwrap(), snapshot);
}

#[test]
fn conversation_survives_a_restart() {
    let conversation = Mission::conversation(Uuid::new_v4(), "Help").unwrap();
    let snapshot = Snapshot::new(conversation, State::Idle, vec![]);
    let json = serde_json::to_value(&snapshot).unwrap();
    assert_eq!(json["mission"]["is_conversation"], true);
    assert_eq!(serde_json::from_value::<Snapshot>(json).unwrap(), snapshot);
}
