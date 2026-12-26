//! Checks that the real API and the demo behave the same way for clients.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ::api::{AgentFactory, Meter, Supervisor, router};
use client::{Api, Demo, Error, Http};
use engine::{BoxError, Brain, Context, Decision, Skill};
use plugins::{
    Approval, Host, Incoming, Manifest, Messenger, Outcome, Outgoing, Plugin, Problem, Telegram,
};
use protocol::{
    AccountDetails, Action, Author, Budget, Channel, CommandOutcome, Computer, Event, Leave,
    MAX_ACCOUNT_NAME, MAX_FILE, MissionStatus, NewAccount, PluginStatus, RESOURCES, State, Text,
    ToolAccess, ToolChoice, Update,
};
use server::Secret;
use skills::files::Workspace;
use store::Store;
use uuid::Uuid;

const TOKEN: &str = "0123456789abcdef0123456789abcdef";

/// Its agents always sleep.
struct Sleepers(Workspace);

impl Brain for Sleepers {
    fn decide(&mut self, context: &Context<'_>) -> Result<Decision, BoxError> {
        Ok(Decision::SleepUntil(
            context.now + Duration::from_secs(3600),
        ))
    }
}

impl AgentFactory for Sleepers {
    fn models(&self) -> Vec<protocol::Model> {
        let model = |id: &str, is_default| protocol::Model {
            id: id.into(),
            provider: "test".into(),
            name: id.into(),
            price: self.setup().price,
            is_default,
        };
        vec![model("test/a", true), model("test/b", false)]
    }

    fn setup(&self) -> protocol::Setup {
        protocol::Setup {
            price: Some(protocol::Price {
                input: 1,
                output: 1,
            }),
            ..protocol::Setup::default()
        }
    }

    fn file(&self, path: &str) -> Result<Vec<u8>, BoxError> {
        self.0.content(path)
    }

    fn workspace(&self) -> Option<Workspace> {
        Some(self.0.clone())
    }

    fn plugins(&self) -> Vec<Arc<dyn Plugin>> {
        vec![
            Arc::new(FakeTelegram),
            Arc::new(plugins::Calendar),
            Arc::new(plugins::Github),
            Arc::new(plugins::Prometheus),
            Arc::new(plugins::Mail),
            Arc::new(plugins::Mcp),
        ]
    }

    fn brain(&self, _: Option<&str>, _: Meter) -> Result<Box<dyn Brain>, BoxError> {
        Ok(Box::new(Self(self.0.clone())))
    }

    fn skills(&self, _: &engine::Mission) -> Vec<Box<dyn Skill>> {
        Vec::new()
    }
}

/// Described as the real one, but reaches nothing.
struct FakeTelegram;

impl Plugin for FakeTelegram {
    fn manifest(&self) -> Manifest {
        Telegram.manifest()
    }

    fn test(&self, host: &dyn Host) -> Result<Text, Problem> {
        if host.load("is_kept")?.is_some() {
            return Ok(Text::untranslated("kept"));
        }
        Err(Problem(Text::untranslated("refused")))
    }

    fn messenger(&self) -> Option<&dyn Messenger> {
        Some(self)
    }
}

impl Messenger for FakeTelegram {
    fn status(&self, host: &dyn Host) -> Result<PluginStatus, Problem> {
        host.save("is_kept", "yes")?;
        let text = Text::untranslated("ready");
        Ok(PluginStatus::On { text })
    }

    fn receive(&self, _: &dyn Host) -> Result<Vec<Incoming>, Problem> {
        std::thread::sleep(Duration::from_millis(20));
        Ok(Vec::new())
    }

    fn send(&self, _: &dyn Host, _: &Outgoing<'_>) -> Result<(), Problem> {
        Ok(())
    }

    fn ask(&self, _: &dyn Host, _: &Approval<'_>) -> Result<String, Problem> {
        Ok(String::new())
    }

    fn settle(&self, _: &dyn Host, _: &str, _: Outcome) -> Result<(), Problem> {
        Ok(())
    }

    fn tell(&self, _: &dyn Host, _: &Text, _: Option<&str>) -> Result<(), Problem> {
        Ok(())
    }
}

/// Runs a real API while `test` is given its address.
fn with_api(test: impl FnOnce(&str)) {
    let directory = std::env::temp_dir().join(format!("client-test-{}", Uuid::new_v4()));
    let store = Store::open(directory.join("api.db")).unwrap();
    let sales = directory.join("workspace/ventes");
    std::fs::create_dir_all(&sales).unwrap();
    std::fs::write(sales.join("bilan.pdf"), b"%PDF-\xff").unwrap();
    let workspace = Workspace::open(directory.join("workspace")).unwrap();
    let supervisor = Supervisor::start(store, Sleepers(workspace)).unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let token = Secret::new(TOKEN, 32).unwrap();
    runtime.spawn(axum::serve(listener, router(supervisor, token, None)).into_future());

    test(&address);
    drop(runtime);
    let _ = std::fs::remove_dir_all(directory);
}

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result.unwrap_err() {
        Error::Refused { code, .. } => code,
        Error::Plugin(_) => "plugin_failed".into(),
        error => panic!("{error:?}"),
    }
}

#[track_caller]
fn wait_until_asleep(api: &dyn Api, id: Uuid) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !matches!(api.mission(id).unwrap().state, State::Sleeping { .. }) {
        assert!(Instant::now() < deadline, "it never sleeps");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Leaves everything as it was.
fn check_files(api: &dyn Api) {
    let project = api.create_project(" Été ").unwrap();
    assert_eq!((project.name.as_str(), project.history_len), ("Été", 0));
    assert_eq!(code(api.create_project("ÉTÉ")), "name_taken");
    assert_eq!(code(api.create_project(" ")), "invalid_project");
    let other = api.create_project("Other").unwrap();
    assert_eq!(code(api.rename_project(other.id, "été")), "name_taken");
    assert_eq!(
        code(api.rename_project(Uuid::nil(), "a")),
        "unknown_project"
    );
    api.delete_project(other.id, true).unwrap();
    assert_eq!(code(api.delete_project(other.id, true)), "unknown_project");

    // It is empty until it is used.
    let folder = project.folder.unwrap();
    let empty = api.folder(&folder).unwrap();
    assert!(empty.entries.is_empty() && empty.project.is_some());
    // Until then, it may follow the name of the project.
    let renamed = api.rename_project(project.id, "Autumn").unwrap();
    let folder = renamed.folder.unwrap();
    assert_eq!(api.folder(&folder).unwrap().project.unwrap().name, "Autumn");
    let given = format!("{folder}/{RESOURCES}/a & b.md");
    api.save_file(&given, "é".as_bytes(), false).unwrap();
    assert_eq!(api.file(&given).unwrap(), "é".as_bytes());
    let renamed = api.rename_project(project.id, "Winter").unwrap();
    assert_eq!(renamed.name, "Winter");
    assert_eq!(renamed.folder.as_ref(), Some(&folder));

    assert_eq!(code(api.save_file(&given, b"no", false)), "file_exists");
    api.save_file(&given, b"yes", true).unwrap();
    assert_eq!(api.file(&given).unwrap(), b"yes");
    assert_eq!(code(api.save_file("a/.env", b"", false)), "invalid_file");
    let big = vec![0; MAX_FILE + 1];
    assert_eq!(code(api.save_file("big", &big, false)), "file_too_big");
    api.save_file("big", &big[1..], false).unwrap();
    api.delete_file("big").unwrap();
    assert_eq!(code(api.delete_file("big")), "unknown_file");

    api.create_folder("notes/old").unwrap();
    assert_eq!(code(api.create_folder("notes")), "file_exists");
    api.move_file(&given, "notes/old/c.md").unwrap();
    assert_eq!(code(api.move_file(&given, "d.md")), "unknown_file");
    assert_eq!(
        code(api.move_file("notes/old/c.md", "notes")),
        "file_exists"
    );
    api.move_file("notes/old", "notes/new").unwrap();
    assert_eq!(api.file("notes/new/c.md").unwrap(), b"yes");
    for path in ["projets", folder.as_str()] {
        assert_eq!(code(api.delete_file(path)), "file_reserved");
        assert_eq!(code(api.move_file(path, "e")), "file_reserved");
    }
    api.delete_file("notes").unwrap();
    api.delete_project(project.id, true).unwrap();
    assert_eq!(api.folder("").unwrap().entries.len(), 1);
}

fn check(api: &dyn Api) {
    assert!(api.missions().unwrap().is_empty());
    let ada = api.create_colleague("Ada", "", None).unwrap();
    assert_eq!(ada.name, "Ada");
    assert_eq!(api.colleagues().unwrap(), std::slice::from_ref(&ada));

    let file = api.file("ventes/bilan.pdf").unwrap();
    assert!(file.starts_with(b"%PDF-"));
    assert_eq!(code(api.file("a & b?.pdf")), "unknown_file");

    let root = api.folder("").unwrap();
    assert_eq!((root.path.as_str(), root.entries.len()), ("", 1));
    assert_eq!(
        (root.entries[0].path.as_str(), root.entries[0].size),
        ("ventes", None)
    );
    let sales = api.folder("ventes").unwrap();
    assert_eq!(sales.entries[0].path, "ventes/bilan.pdf");
    assert!(sales.entries[0].size.is_some());
    assert_eq!(code(api.folder("a & b?")), "unknown_folder");
    assert_eq!(api.projects(), Ok(Vec::new()));
    assert_eq!(code(api.project_history(Uuid::nil(), 0)), "unknown_project");

    check_files(api);

    let draft = api.create_mission(ada.id, "Test", None).unwrap();
    assert_eq!(draft.status, MissionStatus::Draft);
    assert_eq!(draft.state, State::Inactive);
    assert!(draft.running);
    let id = draft.id;
    assert_eq!(api.missions().unwrap(), std::slice::from_ref(&draft));

    assert_eq!(code(api.act(id, &Action::Activate)), "invalid_transition");
    api.act(id, &Action::Submit).unwrap();
    api.act(id, &Action::Activate).unwrap();
    wait_until_asleep(api, id);
    let journal = api.journal(id, 0).unwrap();
    assert_eq!((journal.entries.len(), journal.next), (1, None));
    assert!(api.journal(id, 1).unwrap().entries.is_empty());

    // It wakes up the agent.
    let say = |text: &str| Action::Say { text: text.into() };
    api.act(id, &say("Bonjour")).unwrap();
    wait_until_asleep(api, id);
    let journal = api.journal(id, 1).unwrap().entries;
    let said = Event::HumanSaid {
        text: "Bonjour".into(),
        channel: Channel::Private,
    };
    assert_eq!(journal[0].event, said);
    assert!(matches!(journal.last().unwrap().event, Event::Slept { .. }));
    for text in [" ", &"é".repeat(4_001)] {
        assert_eq!(code(api.act(id, &say(text))), "invalid_message");
    }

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
    assert_eq!(
        code(api.create_colleague(" ", "", None)),
        "invalid_colleague"
    );
    assert_eq!(
        code(api.create_mission(ada.id, " ", None)),
        "invalid_mission"
    );
    let unknown = api.create_mission(Uuid::nil(), "Test", None);
    assert_eq!(code(unknown), "unknown_colleague");

    let paused = api.act(id, &Action::Pause).unwrap();
    assert_eq!(paused.status, MissionStatus::Paused);
    let cancelled = api.act(id, &Action::Cancel).unwrap();
    assert_eq!(cancelled.status, MissionStatus::Cancelled);
    assert_eq!(code(api.act(id, &Action::Cancel)), "mission_over");
    assert_eq!(code(api.act(id, &say("Bonjour"))), "mission_over");
}

fn check_assignments(api: &dyn Api) {
    let ada = api.create_colleague("Ada", "", None).unwrap();
    let bob = api.create_colleague("Bob", "", None).unwrap();
    let id = api.create_mission(ada.id, "Test", None).unwrap().id;
    api.act(id, &Action::Submit).unwrap();

    let mission = api.assign(id, None).unwrap();
    assert_eq!(mission.colleague_id, None);
    assert_eq!(mission.state, State::Inactive);
    let mission = api.act(id, &Action::Activate).unwrap();
    assert_eq!(mission.state, State::Unassigned);
    assert!(mission.running);
    api.act(id, &Action::Pause).unwrap();
    let resumed = api.act(id, &Action::Resume).unwrap();
    assert_eq!(resumed.state, State::Unassigned);

    api.assign(id, Some(ada.id)).unwrap();
    wait_until_asleep(api, id);
    let journal = api.journal(id, 0).unwrap().entries;
    assert_eq!(journal[0].event, Event::Unassigned);
    let colleague = "Ada".to_owned();
    assert_eq!(journal[1].event, Event::Assigned { colleague });

    let nobody = Uuid::new_v4();
    assert_eq!(code(api.assign(id, Some(nobody))), "unknown_colleague");
    assert_eq!(code(api.assign(nobody, None)), "unknown_mission");
    let conversation = api.assign(bob.conversation.id, None);
    assert_eq!(code(conversation), "invalid_transition");

    api.delete_colleague(ada.id).unwrap();
    assert_eq!(code(api.delete_colleague(ada.id)), "unknown_colleague");
    assert_eq!(api.colleagues().unwrap(), std::slice::from_ref(&bob));
    assert_eq!(code(api.mission(ada.conversation.id)), "unknown_mission");
    let mission = api.mission(id).unwrap();
    assert_eq!(mission.colleague_id, None);
    assert_eq!(mission.state, State::Unassigned);

    api.act(id, &Action::Cancel).unwrap();
    assert_eq!(code(api.assign(id, Some(bob.id))), "mission_over");
}

#[test]
fn assignments_behave_the_same() {
    check_assignments(&Demo::empty());
    with_api(|address| check_assignments(&Http::new(address, TOKEN).unwrap()));
}

fn check_models(api: &dyn Api) {
    let models = api.models().unwrap();
    assert!(models[0].is_default && !models[1].is_default);
    let (first, second) = (Some(models[0].id.as_str()), Some(models[1].id.as_str()));
    let ada = api.create_colleague("Ada", "", second).unwrap();
    assert_eq!(ada.model.as_deref(), second);
    assert_eq!(ada.conversation.model, None);
    let ada = api.set_model(ada.id, first).unwrap();
    assert_eq!(ada.model.as_deref(), first);
    assert_eq!(api.set_model(ada.id, None).unwrap().model, None);

    let talk = ada.conversation.id;
    let changed = api.set_mission_model(talk, second).unwrap();
    assert_eq!(changed.model.as_deref(), second);
    let known = api.colleagues().unwrap().remove(0);
    assert_eq!(
        (known.model, known.conversation.model),
        (None, changed.model)
    );

    let mission = api.create_mission(ada.id, "Test", second).unwrap();
    assert_eq!(mission.model.as_deref(), second);
    let id = mission.id;
    assert_eq!(api.set_mission_model(id, None).unwrap().model, None);

    let unknown = Some("test/unknown");
    assert_eq!(code(api.set_model(ada.id, unknown)), "unknown_model");
    assert_eq!(code(api.set_mission_model(id, unknown)), "unknown_model");
    assert_eq!(
        code(api.create_colleague("Bob", "", unknown)),
        "unknown_model"
    );
    assert_eq!(
        code(api.create_mission(ada.id, "Test", unknown)),
        "unknown_model"
    );
    let nobody = Uuid::nil();
    assert_eq!(code(api.set_model(nobody, None)), "unknown_colleague");
    assert_eq!(code(api.set_mission_model(nobody, None)), "unknown_mission");
    assert_eq!(api.colleagues().unwrap().len(), 1);
    api.act(id, &Action::Cancel).unwrap();
    assert_eq!(code(api.set_mission_model(id, second)), "mission_over");
}

#[test]
fn models_behave_the_same() {
    check_models(&Demo::empty());
    with_api(|address| check_models(&Http::new(address, TOKEN).unwrap()));
}

fn check_caps(api: &dyn Api) {
    let ada = api.create_colleague("Ada", "", None).unwrap().id;
    let administration = api.administration().unwrap();
    assert_eq!(administration.month, protocol::Spent::default());
    assert_eq!(administration.days.len(), 30);
    assert!(administration.missions.is_empty());
    let cap = || api.administration().unwrap().colleagues[0].cap;
    assert_eq!(cap(), None);
    api.set_cap(ada, Some(1_500_000)).unwrap();
    assert_eq!(cap(), Some(1_500_000));
    api.set_cap(ada, Some(u64::MAX)).unwrap();
    assert_eq!(cap(), Some(protocol::MAX_CAP));
    api.set_cap(ada, None).unwrap();
    assert_eq!(cap(), None);
    assert_eq!(code(api.set_cap(Uuid::nil(), None)), "unknown_colleague");

    let budget = || api.administration().unwrap().budget.unwrap();
    let alert = Some(80);
    let monthly = None;
    assert_eq!(budget(), Budget { monthly, alert });
    let small = Budget {
        monthly: Some(1_500_000),
        alert: None,
    };
    api.set_budget(small).unwrap();
    assert_eq!(budget(), small);
    // Nothing is spent.
    assert_eq!(api.general_channel().unwrap().budget, None);
    for wrong in [0, 100] {
        let alert = Some(wrong);
        let refused = api.set_budget(Budget { monthly, alert });
        assert_eq!(code(refused), "invalid_budget");
    }
    api.set_budget(Budget { monthly, alert }).unwrap();
}

#[test]
fn caps_behave_the_same() {
    check_caps(&Demo::empty());
    with_api(|address| check_caps(&Http::new(address, TOKEN).unwrap()));
}

fn check_computers(api: &dyn Api) {
    let blocked = || api.administration().unwrap().blocked_commands.unwrap();
    assert_eq!(blocked(), protocol::BLOCKED_COMMANDS);
    api.block_commands(&["Git  push".into(), "sudo".into(), "sudo".into()])
        .unwrap();
    assert_eq!(blocked(), ["git push", "sudo"]);
    let refused = api.block_commands(&["*".into()]);
    assert_eq!(code(refused), "invalid_blocked_commands");
    api.block_commands(&[]).unwrap();
    assert!(blocked().is_empty());

    let (id, system) = (Uuid::new_v4(), "macOS, zsh".into());
    api.offer_computer(id, &Computer { system }).unwrap();
    // Nobody approved it.
    assert_eq!(api.claim_command(Uuid::new_v4(), "ls").unwrap(), None);
    let outcome = CommandOutcome {
        code: Some(0),
        output: String::new(),
        is_cut: false,
    };
    let refused = api.finish_command(Uuid::new_v4(), &outcome);
    assert_eq!(code(refused), "unknown_command");
    for _ in 0..2 {
        api.withdraw_computer(id).unwrap();
    }
}

#[test]
fn computers_behave_the_same() {
    check_computers(&Demo::empty());
    with_api(|address| check_computers(&Http::new(address, TOKEN).unwrap()));
}

fn check_sites(api: &dyn Api) {
    let sites = || api.administration().unwrap().sites;
    assert!(sites().is_empty());
    for site in ["rust-lang.org", "Flutter.dev", "flutter.dev"] {
        api.trust_site(site).unwrap();
    }
    assert_eq!(sites(), ["flutter.dev", "rust-lang.org"]);
    api.distrust_site("flutter.dev").unwrap();
    api.distrust_site("unknown.org").unwrap();
    assert_eq!(sites(), ["rust-lang.org"]);
    for invalid in ["", "com", "a.com/b", "../a.com"] {
        assert_eq!(code(api.trust_site(invalid)), "invalid_site");
    }
}

#[test]
fn sites_behave_the_same() {
    check_sites(&Demo::empty());
    with_api(|address| check_sites(&Http::new(address, TOKEN).unwrap()));
}

fn check_plugins(api: &dyn Api) {
    let plugin = || api.administration().unwrap().plugins.remove(0);
    let values = |token: &str| BTreeMap::from([("token".to_owned(), token.to_owned())]);
    let none = BTreeMap::new();
    assert_eq!(plugin().status, PluginStatus::Off);
    assert_eq!(plugin().settings[0].kind, protocol::SettingKind::Secret);
    assert_eq!(code(api.test_plugin("telegram", &none)), "invalid_settings");
    assert_eq!(
        code(api.test_plugin("telegram", &values("no"))),
        "plugin_failed"
    );
    for invalid in [none.clone(), values(" "), [("a".into(), "b".into())].into()] {
        assert_eq!(
            code(api.set_up_plugin("telegram", &invalid)),
            "invalid_settings"
        );
    }
    assert_eq!(
        code(api.set_up_plugin("other", &values("1:a"))),
        "unknown_plugin"
    );
    assert_eq!(code(api.remove_plugin("other")), "unknown_plugin");
    assert_eq!(plugin().status, PluginStatus::Off);

    api.set_up_plugin("telegram", &values("1:a")).unwrap();
    assert_ne!(plugin().status, PluginStatus::Off);
    let deadline = Instant::now() + Duration::from_secs(5);
    while plugin().status == PluginStatus::Starting {
        assert!(Instant::now() < deadline, "it never starts");
    }
    api.test_plugin("telegram", &none).unwrap();
    let described = serde_json::to_string(&api.administration().unwrap()).unwrap();
    assert!(!described.contains("1:a"), "secrets are never given");
    api.remove_plugin("telegram").unwrap();
    assert_eq!(plugin().status, PluginStatus::Off);
}

#[test]
fn plugins_behave_the_same() {
    check_plugins(&Demo::empty());
    with_api(|address| check_plugins(&Http::new(address, TOKEN).unwrap()));
}

fn check_github(api: &dyn Api) {
    let plugin = || api.administration().unwrap().plugins.remove(2);
    let mut values = BTreeMap::from([("repositories".to_owned(), "me/my-app".to_owned())]);
    let refused = api.set_up_plugin("github", &values);
    assert_eq!(code(refused), "invalid_settings");
    values.insert("token".into(), "secret".into());
    api.set_up_plugin("github", &values).unwrap();
    assert_eq!(plugin().accounts.len(), 1);
    api.remove_plugin("github").unwrap();
}

#[test]
fn github_behaves_the_same() {
    let demo = Demo::empty();
    check_github(&demo);
    let shown = demo.administration().unwrap().plugins.remove(2);
    with_api(|address| {
        let api = Http::new(address, TOKEN).unwrap();
        check_github(&api);
        assert_eq!(api.administration().unwrap().plugins.remove(2), shown);
    });
}

fn check_accounts(api: &dyn Api) {
    let accounts = || api.administration().unwrap().plugins.remove(3).accounts;
    let values = || BTreeMap::from([("url".to_owned(), "http://127.0.0.1:9".to_owned())]);
    let new = |name: &str| NewAccount {
        name: name.into(),
        values: values(),
    };
    let details = |name: &str, colleagues| AccountDetails {
        name: name.into(),
        colleagues,
    };
    let ada = api.create_colleague("Ada", "", None).unwrap().id;
    api.set_up_plugin("prometheus", &values()).unwrap();
    api.add_account("prometheus", &new(" Home ")).unwrap();
    for name in ["", "home", &"a".repeat(MAX_ACCOUNT_NAME + 1)] {
        let refused = api.add_account("prometheus", &new(name));
        assert_eq!(code(refused), "invalid_account");
    }
    let telegram = NewAccount {
        name: "Work".into(),
        values: BTreeMap::from([("token".into(), "1:a".into())]),
    };
    assert_eq!(
        code(api.add_account("telegram", &telegram)),
        "invalid_account"
    );
    assert_eq!(code(api.add_account("other", &new("a"))), "unknown_plugin");

    let all = accounts();
    let id = all[1].id.as_str();
    assert_eq!((all[0].id.as_str(), id), ("prometheus", "prometheus__home"));
    assert_eq!((all[0].name.as_str(), all[1].name.as_str()), ("", "Home"));
    api.change_account(id, &details("House", Some(vec![ada])))
        .unwrap();
    assert_eq!(accounts()[1].name, "House");
    assert_eq!(accounts()[1].colleagues, Some(vec![ada]));
    let refused = api.change_account(id, &details(" ", None));
    assert_eq!(code(refused), "invalid_account");
    let refused = api.change_account(id, &details("House", Some(vec![Uuid::new_v4()])));
    assert_eq!(code(refused), "unknown_colleague");
    let refused = api.change_account("prometheus__x", &details("X", None));
    assert_eq!(code(refused), "unknown_plugin");

    // Its settings change without its name.
    api.set_up_plugin(id, &values()).unwrap();
    assert_eq!(accounts()[1].name, "House");
    api.delete_colleague(ada).unwrap();
    assert_eq!(accounts()[1].colleagues, Some(Vec::new()));
    api.remove_plugin("prometheus").unwrap();
    assert_eq!(accounts().len(), 1);
    api.remove_plugin(id).unwrap();
    assert!(accounts().is_empty());
}

#[test]
fn accounts_behave_the_same() {
    check_accounts(&Demo::empty());
    with_api(|address| check_accounts(&Http::new(address, TOKEN).unwrap()));
}

fn check_mail(api: &dyn Api) {
    let mail = || api.administration().unwrap().plugins.remove(4);
    let mut values = BTreeMap::new();
    for (key, value) in [
        ("address", "ada@example.com"),
        ("password", "secret"),
        // Nobody listens there.
        ("imap", "127.0.0.1:9"),
    ] {
        values.insert(key.to_owned(), value.to_owned());
    }
    let refused = api.set_up_plugin("mail", &values);
    assert_eq!(code(refused), "invalid_settings");
    values.insert("smtp".into(), "127.0.0.1:9".into());
    let settings = mail().settings;
    let optional: Vec<_> = settings.iter().filter(|s| s.is_optional).collect();
    assert_eq!((optional.len(), optional[0].key.as_str()), (1, "user"));
    api.set_up_plugin("mail", &values).unwrap();
    values.insert("user".into(), "ada".into());
    api.set_up_plugin("mail", &values).unwrap();
    assert_eq!(mail().accounts.len(), 1);
    values.insert("other".into(), "x".into());
    let refused = api.set_up_plugin("mail", &values);
    assert_eq!(code(refused), "invalid_settings");
}

#[test]
fn mail_behaves_the_same() {
    check_mail(&Demo::empty());
    with_api(|address| check_mail(&Http::new(address, TOKEN).unwrap()));
}

/// A server of MCP with the same tools as the demo, that answers with events.
fn mcp_server() -> String {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/mcp", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for client in server.incoming() {
            let mut client = client.unwrap();
            let mut reader = BufReader::new(client.try_clone().unwrap());
            let (mut head, mut size) = (String::new(), 0);
            while reader.read_line(&mut head).unwrap() > 2 {
                let line = head.lines().last().unwrap().to_lowercase();
                if let Some(value) = line.strip_prefix("content-length:") {
                    size = value.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; size];
            reader.read_exact(&mut body).unwrap();
            let body = String::from_utf8(body).unwrap();
            assert!(head.starts_with("POST /mcp HTTP"), "{head}");
            assert!(head.contains("authorization: Bearer t0ken\r\n"), "{head}");
            let result = if body.contains("\"initialize\"") {
                r#"{"protocolVersion":"2025-06-18"}"#
            } else if body.contains("tools/list") {
                r#"{"tools":[{"name":"list_issues"},{"name":"create_issue"},{"name":"send_report"}]}"#
            } else {
                "{}"
            };
            let event = format!("data: {{\"id\":1,\"result\":{result}}}\n\n");
            let answer = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close";
            // The client may leave without waiting for the end.
            let _ = write!(client, "{answer}\r\n\r\n{event}");
        }
    });
    address
}

fn check_tools(api: &dyn Api) {
    let plugin = || api.administration().unwrap().plugins.remove(5);
    let mut values = BTreeMap::from([("url".to_owned(), mcp_server())]);
    values.insert("token".into(), "t0ken".into());
    let refused = api.set_up_plugin("mcp", &values);
    assert_eq!(code(refused), "invalid_account");
    assert!(plugin().has_choice && plugin().settings[1].is_optional);
    api.test_plugin("mcp", &values).unwrap();
    let new = NewAccount {
        name: "GitHub".into(),
        values,
    };
    api.add_account("mcp", &new).unwrap();
    let tools = || plugin().accounts.remove(0).tools;
    let start = Instant::now();
    while tools().is_empty() {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    }
    let all = tools();
    let names: Vec<_> = all.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(names, ["list_issues", "create_issue", "send_report"]);
    assert!(all.iter().all(|tool| tool.access == ToolAccess::Off));

    let choice = |name: &str, access| ToolChoice {
        tools: BTreeMap::from([(name.to_owned(), access)]),
    };
    let access = || tools().iter().map(|tool| tool.access).collect::<Vec<_>>();
    let id = "mcp__github";
    api.choose_tools(id, &choice("create_issue", ToolAccess::Ask))
        .unwrap();
    assert_eq!(
        access(),
        [ToolAccess::Off, ToolAccess::Ask, ToolAccess::Off]
    );
    // Trying again does not forget the choice.
    api.test_plugin(id, &BTreeMap::new()).unwrap();
    assert_eq!(access()[1], ToolAccess::Ask);
    api.choose_tools(id, &choice("list_issues", ToolAccess::Always))
        .unwrap();
    assert_eq!(
        access(),
        [ToolAccess::Always, ToolAccess::Off, ToolAccess::Off]
    );
    let refused = api.choose_tools(id, &choice("other", ToolAccess::Ask));
    assert_eq!(code(refused), "invalid_settings");
    let refused = api.choose_tools("mcp", &ToolChoice::default());
    assert_eq!(code(refused), "unknown_plugin");
}

#[test]
fn tools_are_chosen_the_same_way() {
    check_tools(&Demo::empty());
    with_api(|address| check_tools(&Http::new(address, TOKEN).unwrap()));
}

fn check_leaves(api: &dyn Api) {
    let eve = api.create_colleague("Eve", "", None).unwrap();
    let id = eve.id;
    assert_eq!((eve.leave, eve.conversation.away), (None, false));
    let mission = api.create_mission(id, "Test", None).unwrap();
    assert!(!mission.away);
    let today = jiff::ZonedDateTime::now().date();
    let next_week = today.saturating_add(jiff::ToSpan::days(7));
    for back in [Some(next_week), None] {
        let leave = Some(Leave { back });
        let away = api.set_leave(id, leave).unwrap();
        assert_eq!((away.leave, away.conversation.away), (leave, true));
        assert!(api.colleagues().unwrap().contains(&away));
        assert!(api.mission(mission.id).unwrap().away);
        // Named, but on leave.
        assert!(api.announce("@Eve ?").unwrap().recipients.is_empty());
        // It is kept.
        let text = "Hello".into();
        let said = api.act(away.conversation.id, &Action::Say { text });
        assert_eq!(said.unwrap().journal_len, away.conversation.journal_len + 1);
    }
    let too_soon = Some(Leave { back: Some(today) });
    assert_eq!(code(api.set_leave(id, too_soon)), "invalid_leave");
    let back = api.set_leave(id, None).unwrap();
    assert_eq!((back.leave, back.conversation.away), (None, false));
    assert!(!api.mission(mission.id).unwrap().away);
    let unknown = api.set_leave(Uuid::new_v4(), None);
    assert_eq!(code(unknown), "unknown_colleague");

    let days = || api.administration().unwrap().auto_leave.unwrap().days;
    assert_eq!(days(), Some(5));
    for chosen in [Some(12), None] {
        api.set_auto_leave(chosen).unwrap();
        assert_eq!(days(), chosen);
    }
    for wrong in [0, 366] {
        assert_eq!(code(api.set_auto_leave(Some(wrong))), "invalid_idle_days");
    }
    assert!(!api.general_channel().unwrap().away);
}

#[test]
fn leaves_behave_the_same() {
    check_leaves(&Demo::empty());
    with_api(|address| check_leaves(&Http::new(address, TOKEN).unwrap()));
}

/// Its agents always wait for a message, and never reply.
fn check_channels(api: &dyn Api) {
    let ada = api.create_colleague("Ada", "", None).unwrap();
    let bob = api.create_colleague("Bob", "", None).unwrap();
    assert_eq!(ada.conversation.state, State::Idle);
    assert_eq!(ada.conversation.status, MissionStatus::Active);
    assert!(api.missions().unwrap().is_empty());
    assert!(api.general().unwrap().is_empty());

    let eve = api.create_colleague("Eve", "Be brief", None).unwrap();
    assert_eq!(eve.instructions, "Be brief");
    assert_eq!(api.instruct(eve.id, "").unwrap().instructions, "");
    let longest = "é".repeat(4_000);
    let eve = api.instruct(eve.id, &longest).unwrap();
    assert_eq!(eve.instructions, longest);
    assert_eq!(api.colleagues().unwrap()[2], eve);
    let longer = longest + "é";
    assert_eq!(code(api.instruct(eve.id, &longer)), "invalid_colleague");
    let refused = api.create_colleague("Max", &longer, None);
    assert_eq!(code(refused), "invalid_colleague");
    assert_eq!((eve.round, &*eve.conversation.promises), (None, &[][..]));
    let morning = jiff::civil::time(9, 5, 0, 0);
    let to_the_second = jiff::civil::time(9, 5, 30, 0);
    let eve = api.set_round(eve.id, Some(to_the_second)).unwrap();
    assert_eq!(eve.round, Some(morning));
    assert_eq!(api.colleagues().unwrap()[2], eve);
    assert_eq!(api.set_round(eve.id, None).unwrap().round, None);
    let unknown = api.set_round(Uuid::new_v4(), None);
    assert_eq!(code(unknown), "unknown_colleague");
    let unknown = api.instruct(Uuid::new_v4(), "");
    assert_eq!(code(unknown), "unknown_colleague");
    api.delete_colleague(eve.id).unwrap();

    // Nobody has written yet, but this must be accepted.
    let now = jiff::Timestamp::now();
    assert_eq!((ada.unread, api.general_unread().unwrap()), (0, 0));
    api.mark_general_read(now).unwrap();
    api.mark_read(ada.id, now).unwrap();
    let nobody = Uuid::new_v4();
    assert_eq!(code(api.mark_read(nobody, now)), "unknown_colleague");

    let id = bob.conversation.id;
    assert_eq!(code(api.act(id, &Action::Cancel)), "invalid_transition");
    let delivery = api.announce("Bonjour").unwrap();
    assert_eq!(delivery.recipients, [ada.id, bob.id]);
    assert_eq!(api.general().unwrap()[0], delivery.message);
    assert_eq!(delivery.message.author, None);
    let said = Event::HumanSaid {
        text: "Bonjour".into(),
        channel: Channel::General,
    };
    assert_eq!(api.journal(id, 0).unwrap().entries[0].event, said);

    api.act(id, &Action::Pause).unwrap();
    assert_eq!(api.announce("Et ?").unwrap().recipients, [ada.id]);
    assert_eq!(api.announce("@Ada ?").unwrap().recipients, [ada.id]);
    // Named, but paused.
    assert!(api.announce("@bob ?").unwrap().recipients.is_empty());
    assert_eq!(code(api.announce(" ")), "invalid_message");
}

#[test]
fn channels_behave_the_same() {
    check_channels(&Demo::empty());
    with_api(|address| check_channels(&Http::new(address, TOKEN).unwrap()));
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
fn connection_is_checked() {
    with_api(|address| {
        let check = |token| Http::new(address, token).unwrap().check();
        assert_eq!(check(TOKEN), Ok(()));
        assert_eq!(check("wrong"), Err(Error::Unauthorized));
        let api = Http::new(address, TOKEN).unwrap();
        assert_eq!(api.version().as_deref(), Ok(client::VERSION));
    });
}

/// The next request gets this answer.
fn answer(status: &str, body: &str) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let length = body.len();
    let answer =
        format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}");
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = stream.read(&mut [0; 4096]).unwrap();
        stream.write_all(answer.as_bytes()).unwrap();
    });
    address
}

#[test]
fn servers_of_other_versions_are_told_apart() {
    let check = |address: String| Http::new(&address, TOKEN).unwrap().check();
    let incompatible = |server: &str, is_older| {
        Err(Error::Incompatible {
            server: server.into(),
            is_older,
        })
    };
    let newer = answer("200 OK", r#"{ "version": "999.0.0", "later": true }"#);
    assert_eq!(check(newer), incompatible("999.0.0", false));
    // Before versions were told.
    let missing = r#"{ "code": "not_found", "message": "this route does not exist" }"#;
    let older = answer("404 Not Found", missing);
    assert_eq!(check(older), incompatible("", true));
    let another = answer("404 Not Found", "<html>");
    assert!(matches!(check(another), Err(Error::InvalidResponse(_))));
}

#[test]
fn token_is_only_sent_encrypted_to_this_machine_or_through_a_vpn() {
    for address in [
        "192.168.1.2:3000",
        "0.0.0.0:3000",
        "example.com:80",
        "",
        "http://example.com",
        "http://203.0.113.7:3000",
        "http://100.128.0.1:3000",
        "http://10.8.0.1",
        "http://10.8.0.1:3000/api",
        "http://10.8.0.1:3000@example.com",
        "https://",
        "https://example.com/api",
        "https://me@example.com",
        "https://example.com?a",
    ] {
        let error = Http::new(address, TOKEN).unwrap_err();
        assert!(matches!(error, Error::InvalidAddress(_)), "{address}");
    }
    for address in [
        "https://collegue.example.com",
        "https://collegue.example.com/",
        "http://10.8.0.1:3000",
        "http://192.168.1.2:3000/",
        "http://100.64.0.1:3000",
        "http://[fd00::1]:3000",
        "https://192.168.1.2:8443",
    ] {
        assert!(Http::new(address, TOKEN).is_ok(), "{address}");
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

fn check_updates(api: &dyn Api) {
    let id = api
        .create_colleague("Ada", "", None)
        .unwrap()
        .conversation
        .id;
    let mut updates = api.updates().unwrap();
    assert_eq!(updates.next(), Some(Update::Everything));
    api.act(id, &Action::Pause).unwrap();
    assert_eq!(updates.next(), Some(Update::Mission { id }));
    api.create_colleague("Bob", "", None).unwrap();
    assert_eq!(updates.next(), Some(Update::Everything));
}

#[test]
fn changes_are_pushed() {
    check_updates(&Demo::empty());
    with_api(|address| {
        check_updates(&Http::new(address, TOKEN).unwrap());
        let wrong = Http::new(address, "wrong").unwrap();
        assert!(matches!(wrong.updates(), Err(Error::Unauthorized)));
    });
}

/// The program could not stop otherwise.
#[test]
fn updates_end_with_the_api() {
    let mut updates = None;
    with_api(|address| {
        updates = Some(Http::new(address, TOKEN).unwrap().updates().unwrap());
    });
    assert_eq!(updates.unwrap().last(), Some(Update::Everything));
}
