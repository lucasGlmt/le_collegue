//! Checks that the real API and the demo behave the same way for clients.

use std::sync::Arc;
use std::time::Duration;

use ::api::{AgentFactory, Supervisor, router};
use client::{Api, Demo, Error, Http};
use engine::{BoxError, Brain, Context, Decision, Skill};
use protocol::{Action, Author, MissionStatus, State};
use server::Secret;
use store::Store;
use uuid::Uuid;

const TOKEN: &str = "0123456789abcdef0123456789abcdef";

/// Its agents always sleep.
struct Sleepers;

impl Brain for Sleepers {
    fn decide(&mut self, context: &Context<'_>) -> Result<Decision, BoxError> {
        Ok(Decision::SleepUntil(
            context.now + Duration::from_secs(3600),
        ))
    }
}

impl AgentFactory for Sleepers {
    fn brain(&self) -> Result<Box<dyn Brain>, BoxError> {
        Ok(Box::new(Self))
    }

    fn skills(&self, _: &engine::Mission) -> Vec<Box<dyn Skill>> {
        Vec::new()
    }
}

/// Runs a real API while `test` is given its address.
fn with_api(test: impl FnOnce(&str)) {
    let directory = std::env::temp_dir().join(format!("client-test-{}", Uuid::new_v4()));
    let store = Store::open(directory.join("api.db")).unwrap();
    let supervisor = Arc::new(Supervisor::start(store, Sleepers).unwrap());
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let token = Secret::new(TOKEN, 32).unwrap();
    runtime.spawn(axum::serve(listener, router(supervisor, token)).into_future());

    test(&address);
    drop(runtime);
    let _ = std::fs::remove_dir_all(directory);
}

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result.unwrap_err() {
        Error::Refused { code, .. } => code,
        error => panic!("{error:?}"),
    }
}

fn check(api: &dyn Api) {
    assert!(api.missions().unwrap().is_empty());
    let ada = api.create_colleague("Ada").unwrap();
    assert_eq!(ada.name, "Ada");
    assert_eq!(api.colleagues().unwrap(), std::slice::from_ref(&ada));

    let draft = api.create_mission(ada.id, "Test").unwrap();
    assert_eq!(draft.status, MissionStatus::Draft);
    assert_eq!(draft.state, State::Inactive);
    assert!(draft.running);
    let id = draft.id;
    assert_eq!(api.missions().unwrap(), std::slice::from_ref(&draft));

    assert_eq!(code(api.act(id, &Action::Activate)), "invalid_transition");
    api.act(id, &Action::Submit).unwrap();
    api.act(id, &Action::Activate).unwrap();
    while !matches!(api.mission(id).unwrap().state, State::Sleeping { .. }) {
        std::thread::sleep(Duration::from_millis(5));
    }
    let journal = api.journal(id, 0).unwrap();
    assert_eq!((journal.entries.len(), journal.next), (1, None));
    assert!(api.journal(id, 1).unwrap().entries.is_empty());

    let note = |title: &str| Action::SaveNote {
        title: title.into(),
        text: "é".into(),
    };
    api.act(id, &note("b")).unwrap();
    api.act(id, &note("a")).unwrap();
    let notes = api.notes(id).unwrap();
    let titles: Vec<_> = notes.iter().map(|note| note.title.as_str()).collect();
    assert_eq!(titles, ["a", "b"]);
    assert_eq!(notes[0].author, Author::Human);
    let delete = Action::DeleteNote { title: "a".into() };
    api.act(id, &delete).unwrap();

    let approve = Action::Approve { request: 0 };
    assert_eq!(code(api.act(id, &approve)), "nothing_pending");
    assert_eq!(code(api.act(id, &delete)), "unknown_note");
    assert_eq!(code(api.act(id, &note(" "))), "invalid_note");
    assert_eq!(code(api.mission(Uuid::nil())), "unknown_mission");
    assert_eq!(code(api.create_colleague(" ")), "invalid_colleague");
    assert_eq!(code(api.create_mission(ada.id, " ")), "invalid_mission");
    let unknown = api.create_mission(Uuid::nil(), "Test");
    assert_eq!(code(unknown), "unknown_colleague");

    let paused = api.act(id, &Action::Pause).unwrap();
    assert_eq!(paused.status, MissionStatus::Paused);
    let cancelled = api.act(id, &Action::Cancel).unwrap();
    assert_eq!(cancelled.status, MissionStatus::Cancelled);
    assert_eq!(code(api.act(id, &Action::Cancel)), "mission_over");
}

#[test]
fn real_api_and_demo_behave_the_same() {
    check(&Demo::empty());
    with_api(|address| check(&Http::new(address, TOKEN).unwrap()));
}

#[test]
fn failures_are_told_apart() {
    with_api(|address| {
        let wrong = Http::new(address, "wrong").unwrap();
        assert_eq!(wrong.missions(), Err(Error::Unauthorized));
    });
    let nobody = Http::new("127.0.0.1:1", TOKEN).unwrap();
    assert!(matches!(nobody.missions(), Err(Error::Unreachable(_))));
}

#[test]
fn token_is_only_sent_to_this_machine() {
    for address in ["192.168.1.2:3000", "0.0.0.0:3000", "example.com:80", ""] {
        let error = Http::new(address, TOKEN).unwrap_err();
        assert!(matches!(error, Error::InvalidAddress(_)), "{address}");
    }
    let http = Http::new("[::1]:3000", TOKEN).unwrap();
    assert!(!format!("{http:?}").contains(TOKEN));
}

#[test]
fn demo_requests_can_be_replied_to() {
    let demo = Demo::new();
    let missions = demo.missions().unwrap();
    let reply = |mission: &protocol::Mission, action: Action| demo.act(mission.id, &action);

    let State::AwaitingApproval { request, .. } = missions[0].state else {
        panic!("{:?}", missions[0]);
    };
    let outdated = Action::Approve { request: 99 };
    assert!(reply(&missions[0], outdated).is_err());
    let updated = reply(&missions[0], Action::Approve { request }).unwrap();
    assert!(matches!(updated.state, State::Sleeping { .. }));

    let State::AwaitingAnswer { request, .. } = missions[1].state else {
        panic!("{:?}", missions[1]);
    };
    let answer = Action::Answer {
        request,
        answer: "Oui".into(),
    };
    reply(&missions[1], answer).unwrap();

    let page = demo.journal(missions[2].id, 0).unwrap();
    assert_eq!(page.next, Some(50));
    assert_eq!(demo.journal(missions[2].id, 50).unwrap().next, None);
}
