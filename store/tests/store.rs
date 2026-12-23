//! Stores missions in a real database file.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use engine::{Colleague, Entry, Event, Mission, MissionStatus, Snapshot, State};
use rusqlite::Connection;
use store::{Store, StoreError};
use uuid::Uuid;

/// A database deleted at the end of the test.
struct Database(PathBuf);

impl Database {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("store-test-{}", Uuid::new_v4())))
    }

    /// Inside a subdirectory, which does not exist yet.
    fn path(&self) -> PathBuf {
        self.0.join("data").join("agents.db")
    }

    fn open(&self) -> Store {
        Store::open(self.path()).unwrap()
    }

    /// Creates the database from the SQL of a previous version.
    fn create(&self, sql: &str) {
        fs::create_dir_all(self.path().parent().unwrap()).unwrap();
        let connection = Connection::open(self.path()).unwrap();
        connection.execute_batch(sql).unwrap();
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn at(seconds: u64, nanos: u32) -> SystemTime {
    UNIX_EPOCH + Duration::new(seconds, nanos)
}

fn slept(seconds: u64) -> Entry {
    Entry {
        at: at(seconds, 123_456_789),
        event: Event::Slept {
            until: at(seconds + 60, 0),
        },
    }
}

fn mission(colleague: &Colleague) -> Mission {
    let mut mission = Mission::new(colleague.id(), "Sort the inbox").unwrap();
    mission.submit().unwrap();
    mission.activate().unwrap();
    mission
}

/// A store holding a colleague, and a mission that is not saved yet.
fn setup() -> (Database, Store, Mission) {
    let database = Database::new();
    let mut store = database.open();
    let ada = Colleague::new("Ada").unwrap();
    store.save_colleague(&ada).unwrap();
    (database, store, mission(&ada))
}

#[test]
fn everything_is_found_after_reopening() {
    let (database, mut store, mission) = setup();
    let sleeping = State::Sleeping { until: at(60, 5) };
    let snapshot = Snapshot::new(mission, sleeping.clone(), vec![slept(0), slept(60)]);
    store.save(&snapshot).unwrap();
    let colleagues = store.colleagues().unwrap();
    drop(store);

    let store = database.open();
    let id = snapshot.mission().id();
    assert_eq!(store.load(id).unwrap(), Some(snapshot.clone()));
    assert_eq!(store.colleagues().unwrap(), colleagues);
    assert_eq!(colleagues[0].name(), "Ada");

    let missions = store.missions().unwrap();
    assert_eq!(missions.len(), 1);
    assert_eq!(&missions[0].mission, snapshot.mission());
    assert_eq!(missions[0].state, sleeping);
    assert_eq!(missions[0].journal_len, 2);
    assert_eq!(store.mission(id).unwrap().as_ref(), Some(&missions[0]));
}

#[test]
fn saving_again_updates_the_state_and_adds_new_entries() {
    let (_database, mut store, mission) = setup();
    let mut journal = vec![slept(0)];
    let first = Snapshot::new(mission.clone(), State::Ready, journal.clone());
    store.save(&first).unwrap();
    store.save(&first).unwrap();

    let mut mission = mission;
    mission.complete().unwrap();
    journal.extend([slept(60), slept(120)]);
    let second = Snapshot::new(mission, State::Ready, journal);
    store.save(&second).unwrap();

    let id = second.mission().id();
    assert_eq!(store.load(id).unwrap(), Some(second));
    assert_eq!(
        store.missions().unwrap()[0].state,
        State::Inactive(MissionStatus::Completed)
    );
}

#[test]
fn mission_run_twice_at_once_is_a_conflict() {
    let (_database, mut store, mission) = setup();
    let snapshot = |journal| Snapshot::new(mission.clone(), State::Ready, journal);
    let stored = snapshot(vec![slept(0), slept(60)]);
    store.save(&stored).unwrap();

    // Behind the stored journal, or as long but different.
    for journal in [vec![slept(0)], vec![slept(0), slept(61)]] {
        assert!(matches!(
            store.save(&snapshot(journal)),
            Err(StoreError::Conflict(id)) if id == mission.id()
        ));
    }
    assert_eq!(store.load(mission.id()).unwrap(), Some(stored));
}

#[test]
fn mission_of_an_unknown_colleague_is_refused() {
    let (_database, mut store, _) = setup();
    let mission = mission(&Colleague::new("Bob").unwrap());

    let snapshot = Snapshot::new(mission, State::Ready, Vec::new());
    assert!(matches!(store.save(&snapshot), Err(StoreError::Sqlite(_))));
    assert!(store.missions().unwrap().is_empty());
}

#[test]
fn unknown_mission_is_none() {
    let (_database, store, _) = setup();
    assert_eq!(store.load(Uuid::new_v4()).unwrap(), None);
    assert_eq!(store.mission(Uuid::new_v4()).unwrap(), None);
    assert_eq!(store.journal(Uuid::new_v4(), 0, 10).unwrap(), []);
}

#[test]
fn journal_is_read_by_pages() {
    let (_database, mut store, mission) = setup();
    let id = mission.id();
    let journal: Vec<_> = (0..5).map(slept).collect();
    store
        .save(&Snapshot::new(mission, State::Ready, journal.clone()))
        .unwrap();

    assert_eq!(store.journal(id, 0, 2).unwrap(), journal[..2]);
    assert_eq!(store.journal(id, 3, 10).unwrap(), journal[3..]);
    assert_eq!(store.journal(id, 5, 10).unwrap(), []);
}

#[test]
fn colleague_can_be_renamed() {
    let (_database, mut store, _) = setup();
    let ada = &store.colleagues().unwrap()[0];
    let renamed = serde_json::json!({ "id": ada.id(), "name": "Ada L." });
    let renamed: Colleague = serde_json::from_value(renamed).unwrap();

    store.save_colleague(&renamed).unwrap();
    assert_eq!(store.colleagues().unwrap(), [renamed]);
}

#[test]
fn database_can_be_read_while_another_program_writes() {
    let (database, mut store, mission) = setup();
    let reader = database.open();
    store
        .save(&Snapshot::new(mission, State::Ready, vec![slept(0)]))
        .unwrap();
    assert_eq!(reader.missions().unwrap().len(), 1);
}

#[test]
fn time_out_of_range_is_an_error() {
    let (_database, mut store, mission) = setup();
    let until = UNIX_EPOCH - Duration::from_secs(1);
    let snapshot = Snapshot::new(mission, State::Sleeping { until }, Vec::new());
    assert!(matches!(
        store.save(&snapshot),
        Err(StoreError::TimeOutOfRange)
    ));
}

/// If this fails, users can't open their data after an update.
#[test]
fn database_of_version_1_can_still_be_read() {
    let database = Database::new();
    database.create(include_str!("fixtures/v1.sql"));
    let store = database.open();

    let id = |n: u128| Uuid::from_u128(n);
    let text = |s: &str| s.to_string();
    let expected = [
        Event::SkillSucceeded {
            skill: text("list"),
            input: text("a"),
            output: text("it's été"),
        },
        Event::SkillFailed {
            skill: text("list"),
            input: text("b"),
            error: text("oops"),
        },
        Event::ApprovalRequested {
            skill: text("send"),
            input: text("c"),
        },
        Event::ApprovalGranted {
            skill: text("send"),
            input: text("c"),
        },
        Event::ApprovalDenied {
            skill: text("send"),
            input: text("d"),
            reason: text("no"),
        },
        Event::HumanAsked {
            question: text("Why?"),
        },
        Event::HumanAnswered {
            question: text("Why?"),
            answer: text("Because"),
        },
        Event::BrainFailed {
            error: text("timeout"),
        },
        Event::StepLimitReached,
        Event::Slept { until: at(60, 5) },
        Event::Completed {
            summary: text("done"),
        },
    ];
    let snapshot = store.load(id(1)).unwrap().unwrap();
    assert_eq!(snapshot.mission().objective(), "Mission 1");
    assert_eq!(snapshot.mission().colleague_id(), id(12));
    assert_eq!(snapshot.journal().len(), expected.len());
    for (i, (entry, event)) in snapshot.journal().iter().zip(expected).enumerate() {
        assert_eq!(entry.at, at(i as u64, i as u32));
        assert_eq!(entry.event, event);
    }

    let states: Vec<_> = store
        .missions()
        .unwrap()
        .into_iter()
        .map(|overview| overview.state)
        .collect();
    assert_eq!(
        states,
        [
            State::Ready,
            State::Sleeping { until: at(60, 5) },
            State::Inactive(MissionStatus::Paused),
            State::AwaitingAnswer {
                question: text("Why?")
            },
        ]
    );
    assert_eq!(
        store.load(id(3)).unwrap().unwrap().state(),
        &State::AwaitingApproval {
            skill: text("send"),
            input: text("x")
        }
    );
}
