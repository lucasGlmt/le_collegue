//! Stores missions in a real database file.

use std::fs;
use std::path::PathBuf;
use std::slice;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use engine::{
    Author, Channel, Colleague, Entry, Event, Memory, Mission, MissionStatus, Project, Report,
    Snapshot, Sprint, State, project::Action,
};
use rusqlite::Connection;
use store::{Account, Expense, GeneralMessage, Spending, Store, StoreError};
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
fn databases_of_previous_versions_can_still_be_read() {
    let v1 = check_fixture(include_str!("fixtures/v1.sql"), vec![]);
    assert_eq!(v1, Memory::default());

    let text = |s: &str| s.to_string();
    let new_events = vec![
        Event::NoteSaved {
            title: text("done"),
            text: text("monday"),
        },
        Event::NoteDeleted { title: text("old") },
        Event::NoteRejected {
            title: text("tone"),
            error: text("no"),
        },
    ];
    let v2 = check_fixture(include_str!("fixtures/v2.sql"), new_events.clone());
    let mut expected = Memory::default();
    expected
        .save(at(11, 11), Author::Agent, "done", "monday")
        .unwrap();
    expected
        .save(at(1, 1), Author::Human, "tone", "poli, s'il te plaît")
        .unwrap();
    assert_eq!(v2, expected);
    let v3 = check_fixture(include_str!("fixtures/v3.sql"), new_events.clone());
    assert_eq!(v3, expected);
    let v4 = check_fixture(include_str!("fixtures/v4.sql"), new_events.clone());
    assert_eq!(v4, expected);
    let v5 = check_fixture(include_str!("fixtures/v5.sql"), new_events.clone());
    assert_eq!(v5, expected);
    let v6 = check_fixture(include_str!("fixtures/v6.sql"), new_events.clone());
    assert_eq!(v6, expected);
    let v7 = check_fixture(include_str!("fixtures/v7.sql"), new_events.clone());
    assert_eq!(v7, expected);
    let v8 = check_fixture(include_str!("fixtures/v8.sql"), new_events.clone());
    assert_eq!(v8, expected);
    let v9 = check_fixture(include_str!("fixtures/v9.sql"), new_events.clone());
    assert_eq!(v9, expected);
    let v10 = check_fixture(include_str!("fixtures/v10.sql"), new_events.clone());
    assert_eq!(v10, expected);
    let v11 = check_fixture(include_str!("fixtures/v11.sql"), new_events.clone());
    assert_eq!(v11, expected);
    let v12 = check_fixture(include_str!("fixtures/v12.sql"), new_events.clone());
    assert_eq!(v12, expected);
    let v13 = check_fixture(include_str!("fixtures/v13.sql"), new_events.clone());
    assert_eq!(v13, expected);
    let v14 = check_fixture(include_str!("fixtures/v14.sql"), new_events.clone());
    assert_eq!(v14, expected);
    let v15 = check_fixture(include_str!("fixtures/v15.sql"), new_events.clone());
    assert_eq!(v15, expected);
    let v16 = check_fixture(include_str!("fixtures/v16.sql"), new_events);
    assert_eq!(v16, expected);
}

#[test]
fn rounds_and_promises_are_kept() {
    let database = Database::new();
    database.create(include_str!("fixtures/v14.sql"));
    let mut store = database.open();
    let colleague = Uuid::from_u128(12);
    assert!(store.rounds().unwrap().is_empty());
    store.save_round(colleague, Some(540), None).unwrap();
    store.round_done(colleague, "2026-12-24").unwrap();
    let round = store::Round {
        at: 540,
        last: Some("2026-12-24".into()),
    };
    assert_eq!(store.rounds().unwrap(), [(colleague, round)].into());
    store.save_round(colleague, None, None).unwrap();
    assert!(store.rounds().unwrap().is_empty());

    let id = Uuid::from_u128(5);
    let (mission, state, mut journal) = {
        let snapshot = store.load(id).unwrap().unwrap();
        let journal = snapshot.journal().to_vec();
        (
            snapshot.mission().clone(),
            snapshot.state().clone(),
            journal,
        )
    };
    let promise = engine::Promise {
        title: "Bilan".into(),
        start: at(9, 0),
        due: at(10, 0),
    };
    for (change, open) in [
        (engine::PromiseChange::Made, vec![promise]),
        (engine::PromiseChange::Kept, vec![]),
    ] {
        journal.push(Entry {
            at: at(5, 0),
            event: Event::PromiseChanged {
                title: "Bilan".into(),
                change,
                open: open.clone(),
            },
        });
        let snapshot = Snapshot::new(mission.clone(), state.clone(), journal.clone());
        store.save(&snapshot).unwrap();
        assert_eq!(store.mission(id).unwrap().unwrap().promises, open);
    }
}

#[test]
fn models_are_kept() {
    let database = Database::new();
    database.create(include_str!("fixtures/v15.sql"));
    let mut store = database.open();
    let (colleague, mission) = (Uuid::from_u128(12), Uuid::from_u128(5));
    let model = |store: &Store| store.mission(mission).unwrap().unwrap().model;
    assert!(store.models().unwrap().is_empty());
    assert_eq!(model(&store), None);

    store.save_model(colleague, Some("a/b")).unwrap();
    store.save_mission_model(mission, Some("c/d")).unwrap();
    // Saving the rest changes nothing to them.
    let snapshot = store.load(mission).unwrap().unwrap();
    store.save(&snapshot).unwrap();
    let ada = store.colleagues().unwrap().remove(0);
    store.save_colleague(&ada).unwrap();
    assert_eq!(store.models().unwrap(), [(colleague, "a/b".into())].into());
    assert_eq!(model(&store).as_deref(), Some("c/d"));

    store.save_model(colleague, None).unwrap();
    store.save_mission_model(mission, None).unwrap();
    assert!(store.models().unwrap().is_empty());
    assert_eq!(model(&store), None);
}

#[test]
fn leaves_are_kept() {
    let database = Database::new();
    database.create(include_str!("fixtures/v16.sql"));
    let mut store = database.open();
    let colleague = Uuid::from_u128(12);
    assert!(store.leaves().unwrap().is_empty());
    assert_eq!(store.leave(colleague).unwrap(), None);
    for back in [Some("2027-01-04".to_owned()), None] {
        let leave = store::Leave { back };
        store.save_leave(colleague, Some(&leave)).unwrap();
        // Saving the rest changes nothing to it.
        let ada = store.colleagues().unwrap().remove(0);
        store.save_colleague(&ada).unwrap();
        assert_eq!(store.leave(colleague).unwrap(), Some(leave.clone()));
        assert_eq!(store.leaves().unwrap(), [(colleague, leave)].into());
    }
    store.save_leave(colleague, None).unwrap();
    assert_eq!(store.leave(colleague).unwrap(), None);
}

#[test]
fn projects_have_different_names() {
    let database = Database::new();
    database.create(include_str!("fixtures/v13.sql"));
    let names = |store: &Store| {
        let mut projects: Vec<_> = store
            .projects()
            .unwrap()
            .into_iter()
            .map(|it| (it.project.id.as_u128(), it.project.name))
            .collect();
        projects.sort();
        projects
    };
    let mut store = database.open();
    // The first one keeps its name, and nobody takes the one of another.
    let expected = [
        (0xf1, "Site"),
        (0xf2, "été"),
        (0xf3, "ÉTÉ ³"),
        (0xf4, "Été ²"),
        (0xf5, "Été ⁴"),
    ]
    .map(|(id, name)| (id, name.to_owned()));
    assert_eq!(names(&store), expected);
    drop(store);
    store = database.open();
    assert_eq!(names(&store), expected);

    let mut find = |name: &str| store.find_or_create_project(name, at(9, 0));
    assert_eq!(find(" ÉTÉ ").unwrap().id, Uuid::from_u128(0xf2));
    let menu = find("Menu").unwrap();
    assert_eq!(find("menu").unwrap(), menu);
    assert!(matches!(find(" "), Err(StoreError::Project(_))));
    let taken = store.create_project("MENU", at(9, 0));
    assert!(matches!(taken, Err(StoreError::NameTaken)));
    let cards = store.create_project("Cards", at(9, 0)).unwrap();
    let taken = store.rename_project(cards.id, "Menu");
    assert!(matches!(taken, Err(StoreError::NameTaken)));
    assert!(store.rename_project(cards.id, " CARDS ").unwrap());
    let renamed = store.project(cards.id).unwrap().unwrap();
    assert_eq!(renamed.project.name, "CARDS");
    assert!(!store.rename_project(Uuid::nil(), "Other").unwrap());
    // Its name is free again.
    assert!(store.delete_project(menu.id).unwrap());
    let other = store.find_or_create_project("Menu", at(9, 0)).unwrap();
    assert_ne!(other.id, menu.id);
}

#[test]
fn conversations_of_version_3_can_still_be_read() {
    let database = Database::new();
    database.create(include_str!("fixtures/v3.sql"));
    let store = database.open();

    let snapshot = store.load(Uuid::from_u128(5)).unwrap().unwrap();
    assert!(snapshot.mission().is_conversation());
    assert_eq!(snapshot.state(), &State::Idle);
    let events: Vec<_> = snapshot.journal().iter().map(|e| e.event.clone()).collect();
    assert_eq!(
        events,
        [
            Event::HumanSaid {
                text: "Hi".into(),
                channel: Channel::Private,
            },
            Event::AgentSaid {
                text: "Hello".into(),
                channel: Channel::General,
            },
            Event::Idled,
        ]
    );
    let general = store.general(10).unwrap();
    assert_eq!(
        general,
        [
            GeneralMessage {
                at: at(0, 0),
                author: None,
                text: "Everyone?".into(),
            },
            GeneralMessage {
                at: at(1, 1),
                author: Some(Uuid::from_u128(12)),
                text: "Hello".into(),
            },
        ]
    );
    // The latest ones.
    assert_eq!(store.general(1).unwrap(), general[1..]);
    // They were seen with the previous version.
    assert!(store.unread().unwrap().is_empty());
}

#[test]
fn colleague_has_a_single_conversation() {
    let (_database, mut store, mission) = setup();
    let mut save = || {
        let mission = Mission::conversation(mission.colleague_id().unwrap(), "Help").unwrap();
        store.save(&Snapshot::new(mission, State::Idle, vec![]))
    };
    save().unwrap();
    assert!(matches!(save(), Err(StoreError::Sqlite(_))));
}

/// Checks what all fixtures have in common, and returns the notes of mission 1.
/// `new_events` are those that version 1 did not have.
fn check_fixture(sql: &str, new_events: Vec<Event>) -> Memory {
    let database = Database::new();
    database.create(sql);
    let store = database.open();

    let id = |n: u128| Uuid::from_u128(n);
    let text = |s: &str| s.to_string();
    let mut expected = vec![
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
    expected.extend(new_events);
    let snapshot = store.load(id(1)).unwrap().unwrap();
    assert_eq!(snapshot.mission().objective(), "Mission 1");
    assert_eq!(snapshot.mission().colleague_id(), Some(id(12)));
    assert_eq!(snapshot.journal().len(), expected.len());
    for (i, (entry, event)) in snapshot.journal().iter().zip(expected).enumerate() {
        assert_eq!(entry.at, at(i as u64, i as u32));
        assert_eq!(entry.event, event);
    }

    let states: Vec<_> = store
        .missions()
        .unwrap()
        .into_iter()
        .filter(|overview| !overview.mission.is_conversation())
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
    assert_eq!(
        store.load(id(2)).unwrap().unwrap().memory(),
        &Memory::default()
    );
    snapshot.memory().clone()
}

#[test]
fn notes_are_saved_replaced_and_deleted() {
    let (_database, mut store, mission) = setup();
    let id = mission.id();
    let mut save = |memory: &Memory| {
        let snapshot =
            Snapshot::new(mission.clone(), State::Ready, vec![]).with_memory(memory.clone());
        store.save(&snapshot).unwrap();
        assert_eq!(store.load(id).unwrap(), Some(snapshot));
        assert_eq!(&store.notes(id).unwrap(), memory);
    };

    let mut memory = Memory::default();
    memory.save(at(1, 2), Author::Agent, "a", "1").unwrap();
    memory.save(at(1, 2), Author::Human, "b", "it's").unwrap();
    save(&memory);
    memory.save(at(3, 4), Author::Agent, "a", "2").unwrap();
    memory.delete(Author::Human, "b").unwrap();
    save(&memory);
    save(&Memory::default());

    assert_eq!(store.notes(Uuid::new_v4()).unwrap(), Memory::default());
}

#[test]
fn messages_of_agents_are_unread_until_marked() {
    let (_database, mut store, other) = setup();
    let ada = other.colleague_id().unwrap();
    let said = |seconds, channel| Entry {
        at: at(seconds, 5),
        event: Event::AgentSaid {
            text: "Hi".into(),
            channel,
        },
    };
    let heard = Entry {
        at: at(4, 0),
        event: Event::HumanSaid {
            text: "Hi".into(),
            channel: Channel::Private,
        },
    };
    let future = SystemTime::now() + Duration::from_secs(3600);
    let general = Entry {
        at: future,
        ..said(0, Channel::General)
    };
    let journal = vec![
        said(1, Channel::Private),
        said(2, Channel::Private),
        said(3, Channel::Private),
        heard,
        general,
    ];
    let conversation = Mission::conversation(ada, "Help").unwrap();
    store
        .save(&Snapshot::new(conversation, State::Idle, journal))
        .unwrap();
    // Missions have no channel.
    let journal = vec![said(1, Channel::Private)];
    store
        .save(&Snapshot::new(other, State::Ready, journal))
        .unwrap();
    assert_eq!(store.unread().unwrap(), [(Some(ada), 3), (None, 1)].into());

    store.mark_read(Some(ada), at(2, 5)).unwrap();
    store.mark_read(Some(ada), at(1, 5)).unwrap();
    store.mark_read(None, future).unwrap();
    assert_eq!(store.unread().unwrap(), [(Some(ada), 1)].into());
}

#[test]
fn missions_outlive_their_colleague_but_not_its_conversation() {
    let (_database, mut store, mission) = setup();
    let ada = mission.colleague_id().unwrap();
    let bob = Colleague::new("Bob").unwrap();
    store.save_colleague(&bob).unwrap();
    let said = |text: &str| Entry {
        at: at(1, 0),
        event: Event::AgentSaid {
            text: text.into(),
            channel: Channel::General,
        },
    };
    let mut memory = Memory::default();
    memory.save(at(1, 2), Author::Agent, "a", "1").unwrap();
    let mut talk = |colleague, text| {
        let conversation = Mission::conversation(colleague, "Help").unwrap();
        let id = conversation.id();
        let snapshot = Snapshot::new(conversation, State::Idle, vec![said(text)]);
        store.save(&snapshot.with_memory(memory.clone())).unwrap();
        id
    };
    let (deleted, kept) = (talk(ada, "Ada"), talk(bob.id(), "Bob"));
    let snapshot = Snapshot::new(mission.clone(), State::Ready, vec![slept(1), said("Hi")]);
    store.save(&snapshot.with_memory(memory.clone())).unwrap();

    assert!(store.delete_colleague(ada).unwrap());
    assert!(!store.delete_colleague(ada).unwrap());
    assert_eq!(store.colleagues().unwrap(), std::slice::from_ref(&bob));
    assert_eq!(store.load(deleted).unwrap(), None);
    assert!(store.journal(deleted, 0, 10).unwrap().is_empty());
    assert_eq!(store.notes(deleted).unwrap(), Memory::default());
    assert!(store.load(kept).unwrap().is_some());
    // Nobody else seems to have written what it said.
    let general = store.general(10).unwrap();
    let authors: Vec<_> = general.iter().map(|message| message.author).collect();
    assert_eq!(authors, [Some(bob.id())]);

    let overview = store.mission(mission.id()).unwrap().unwrap();
    assert_eq!(overview.mission.colleague_id(), None);
    assert_eq!(overview.state, State::Unassigned);
    let snapshot = store.load(mission.id()).unwrap().unwrap();
    assert_eq!(snapshot.journal().len(), 2);
    assert_eq!(snapshot.memory(), &memory);

    // It can be given to someone else.
    let mut mission = snapshot.mission().clone();
    mission.assign(Some(bob.id())).unwrap();
    store
        .save(&Snapshot::new(
            mission.clone(),
            State::Ready,
            snapshot.journal().to_vec(),
        ))
        .unwrap();
    let overview = store.mission(mission.id()).unwrap().unwrap();
    assert_eq!(overview.mission, mission);
    assert_eq!(overview.state, State::Ready);
}

#[test]
fn instructions_of_a_colleague_are_replaced() {
    let database = Database::new();
    let mut store = database.open();
    let mut ada = Colleague::new("Ada").unwrap();
    for instructions in ["", "Be formal.\nIt's important", ""] {
        ada = ada.with_instructions(instructions).unwrap();
        store.save_colleague(&ada).unwrap();
        assert_eq!(store.colleagues().unwrap(), std::slice::from_ref(&ada));
    }
}

#[test]
fn spending_of_version_8_can_still_be_read() {
    let database = Database::new();
    database.create(include_str!("fixtures/v8.sql"));
    let store = database.open();
    let colleague = Uuid::from_u128(12);
    assert_eq!(store.spent(colleague, UNIX_EPOCH).unwrap(), 700);
    assert_eq!(store.caps().unwrap(), [(colleague, 5000)].into());
    assert_eq!(store.spending(UNIX_EPOCH).unwrap().len(), 2);
}

#[test]
fn trusted_sites_are_kept() {
    let database = Database::new();
    database.create(include_str!("fixtures/v9.sql"));
    let mut store = database.open();
    assert_eq!(store.sites().unwrap(), ["rust-lang.org"]);
    store.save_site("flutter.dev").unwrap();
    store.save_site("flutter.dev").unwrap();
    assert_eq!(store.sites().unwrap(), ["flutter.dev", "rust-lang.org"]);
    store.delete_site("rust-lang.org").unwrap();
    drop(store);
    assert_eq!(database.open().sites().unwrap(), ["flutter.dev"]);
}

#[test]
fn accounts_keep_what_plugins_had() {
    let database = Database::new();
    database.create(include_str!("fixtures/v12.sql"));
    let mut store = database.open();
    let settings = |token: &str| [("token".to_owned(), token.to_owned())].into();
    let telegram = Account {
        id: "telegram".into(),
        plugin: "telegram".into(),
        name: String::new(),
        access: None,
    };
    assert_eq!(store.accounts().unwrap(), slice::from_ref(&telegram));
    let token = |store: &Store, id: &str| store.account_settings(id).unwrap();
    assert_eq!(token(&store, "telegram"), settings("12:ab"));
    let chat = |store: &Store, id: &str| store.plugin_state(id, "chat").unwrap();
    assert_eq!(chat(&store, "telegram").as_deref(), Some("7"));
    store.save_plugin_state("telegram", "chat", "8").unwrap();
    assert_eq!(chat(&store, "telegram").as_deref(), Some("8"));

    // Another one, for some colleagues only.
    let (ada, bob) = (
        Colleague::new("Ada").unwrap(),
        Colleague::new("Bob").unwrap(),
    );
    store.save_colleague(&ada).unwrap();
    store.save_colleague(&bob).unwrap();
    let mut work = Account {
        id: "telegram__work".into(),
        name: "Work".into(),
        access: Some(vec![ada.id(), bob.id()]),
        ..telegram.clone()
    };
    store.save_account(&work, Some(&settings("13:cd"))).unwrap();
    store
        .save_plugin_state("telegram__work", "chat", "9")
        .unwrap();
    store.delete_colleague(bob.id()).unwrap();
    work.access = Some(vec![ada.id()]);
    assert_eq!(store.accounts().unwrap(), [telegram.clone(), work.clone()]);

    // Its details change alone.
    work.name = "Office".into();
    work.access = None;
    store.save_account(&work, None).unwrap();
    assert_eq!(store.accounts().unwrap(), [telegram.clone(), work.clone()]);
    assert_eq!(token(&store, "telegram__work"), settings("13:cd"));
    assert_eq!(chat(&store, "telegram__work").as_deref(), Some("9"));
    store.save_account(&work, Some(&settings("14:ef"))).unwrap();
    assert_eq!(token(&store, "telegram__work"), settings("14:ef"));
    assert_eq!(chat(&store, "telegram__work"), None);

    work.access = Some(vec![bob.id()]);
    work.name = "Lost".into();
    assert!(store.save_account(&work, None).is_err());
    assert_eq!(store.accounts().unwrap()[1].name, "Office");

    store.delete_account("telegram__work").unwrap();
    assert_eq!(store.accounts().unwrap(), [telegram]);
    assert!(token(&store, "telegram__work").is_empty());
    assert_eq!(token(&store, "telegram"), settings("12:ab"));
}

#[test]
fn spending_is_grouped_and_outlives_colleagues() {
    let database = Database::new();
    let mut store = database.open();
    let ada = Colleague::new("Ada").unwrap();
    store.save_colleague(&ada).unwrap();
    let chat = Mission::conversation(ada.id(), "Help").unwrap();
    let chat_id = chat.id();
    store
        .save(&Snapshot::new(chat, State::Idle, Vec::new()))
        .unwrap();

    let expense = |cost| Expense {
        model: "small".into(),
        input: 10,
        cached_input: 5,
        output: 2,
        cost,
    };
    store
        .save_expense(at(899, 0), chat_id, &expense(Some(1)))
        .unwrap();
    store
        .save_expense(at(900, 0), chat_id, &expense(Some(20)))
        .unwrap();
    store
        .save_expense(at(1799, 9), chat_id, &expense(None))
        .unwrap();
    assert_eq!(store.spent(ada.id(), UNIX_EPOCH).unwrap(), 21);
    assert_eq!(store.spent(ada.id(), at(900, 0)).unwrap(), 20);
    let grouped = Spending {
        at: at(900, 0),
        colleague: Some(ada.id()),
        mission: Some(chat_id),
        requests: 2,
        unpriced: 1,
        cost: 20,
    };
    assert_eq!(store.spending(at(900, 0)).unwrap(), [grouped]);

    assert_eq!(store.cap(ada.id()).unwrap(), None);
    store.save_cap(ada.id(), Some(7)).unwrap();
    // Instructing it changes nothing to its cap.
    store.save_colleague(&ada).unwrap();
    assert_eq!(store.cap(ada.id()).unwrap(), Some(7));

    assert!(store.delete_colleague(ada.id()).unwrap());
    let left = store.spending(UNIX_EPOCH).unwrap();
    assert_eq!(left.iter().map(|spending| spending.cost).sum::<u64>(), 21);
    assert!(
        left.iter()
            .all(|s| s.colleague.is_none() && s.mission.is_none())
    );
}

#[test]
fn running_sprint_is_listed_but_never_unread() {
    let (_database, mut store, mission) = setup();
    let (id, ada) = (mission.id(), mission.colleague_id().unwrap());
    let mut sprint = Sprint::new(0, &["Read".to_owned()]).unwrap();
    let changed = |sprint: &Sprint| Entry {
        at: at(1, 0),
        event: Event::SprintChanged {
            sprint: sprint.clone(),
        },
    };
    let mut journal = vec![changed(&sprint)];
    let mut save = |mission: &Mission, journal: &[Entry]| {
        let snapshot = Snapshot::new(mission.clone(), State::Ready, journal.to_vec());
        store.save(&snapshot).unwrap();
        store.mission(id).unwrap().unwrap().sprint
    };
    assert_eq!(save(&mission, &journal), Some(sprint.clone()));
    let running = journal.clone();
    sprint.finish_step().unwrap();
    journal.push(changed(&sprint));
    assert_eq!(save(&mission, &journal), None);

    // Nobody goes on with the sprint of a cancelled mission.
    let mut cancelled = Mission::new(ada, "Test").unwrap();
    cancelled.cancel().unwrap();
    let cancelled_id = cancelled.id();
    store
        .save(&Snapshot::new(cancelled, State::Ready, running))
        .unwrap();
    assert_eq!(store.mission(cancelled_id).unwrap().unwrap().sprint, None);

    let reported = Entry {
        at: at(1, 0),
        event: Event::MissionReported {
            mission: id,
            objective: "Test".into(),
            report: Report::Sprint { sprint },
        },
    };
    let conversation = Mission::conversation(ada, "Help").unwrap();
    store
        .save(&Snapshot::new(conversation, State::Idle, vec![reported]))
        .unwrap();
    assert!(store.unread().unwrap().is_empty());
}

#[test]
fn history_of_a_project_is_shared_and_outlives_colleagues() {
    let (_database, mut store, mission) = setup();
    let ada = mission.colleague_id().unwrap();
    let project = Project::new("Report").unwrap();
    let entry = |seconds, event| Entry {
        at: at(seconds, 0),
        event,
    };
    let opened = |seconds| {
        let project = project.clone();
        entry(seconds, Event::ProjectOpened { project })
    };
    let noted = |seconds, text: &str| entry(seconds, Event::ProjectNoted { text: text.into() });
    let save = |store: &mut Store, mission: &Mission, journal: &[Entry]| {
        let snapshot = Snapshot::new(mission.clone(), State::Ready, journal.to_vec());
        store.save(&snapshot).unwrap();
    };
    let read = |store: &Store| -> Vec<_> {
        let history = store.project_history(project.id, 0, 100).unwrap();
        let named = history.into_iter();
        named
            .map(|line| (line.author.map(|author| author.name), line.action))
            .collect()
    };

    let mut journal = vec![slept(1), opened(2)];
    save(&mut store, &mission, &journal);
    journal.push(noted(3, "in euros"));
    // Saving twice adds nothing.
    save(&mut store, &mission, &journal);
    save(&mut store, &mission, &journal);

    // In a conversation, which is deleted with its colleague.
    let zoe = Colleague::new("Zoé").unwrap();
    store.save_colleague(&zoe).unwrap();
    let chat = Mission::conversation(zoe.id(), "Help").unwrap();
    save(&mut store, &chat, &[opened(4), noted(5, "read")]);
    assert!(store.delete_colleague(zoe.id()).unwrap());

    let request = Action::Requested {
        text: "Sort the inbox".into(),
    };
    let note = |text: &str| Action::Noted { text: text.into() };
    let (ada_name, zoe_name) = (Some("Ada".to_owned()), Some("Zoé".to_owned()));
    let expected = [
        (None, request),
        (ada_name.clone(), Action::Joined),
        (ada_name, note("in euros")),
        (zoe_name.clone(), Action::Joined),
        (zoe_name, note("read")),
    ];
    assert_eq!(read(&store), expected);

    let overview = store.project(project.id).unwrap().unwrap();
    assert_eq!(overview.created_at, at(2, 0));
    assert_eq!((overview.updated_at, overview.history_len), (at(5, 0), 5));
    assert_eq!(store.projects().unwrap(), [overview]);
    let open = |latest| store.open_project(project.id, latest).unwrap().unwrap();
    assert_eq!((open(2).omitted, open(2).history.len()), (2, 3));
    assert_eq!((open(9).omitted, open(9).history.len()), (0, 5));
    assert_eq!(open(2).history[2].action, note("read"));

    // Those who still work on it are not disturbed, and it does not come back.
    assert!(store.delete_project(project.id).unwrap());
    assert!(!store.delete_project(project.id).unwrap());
    journal.push(noted(6, "late"));
    save(&mut store, &mission, &journal);
    assert_eq!(store.mission(mission.id()).unwrap().unwrap().journal_len, 4);
    assert!(store.projects().unwrap().is_empty());
    assert_eq!(store.project(project.id).unwrap(), None);
    assert_eq!(mission.colleague_id(), Some(ada));
}
