//! The skills given to agents in production.

use std::time::{Duration, Instant};

use api::{AgentFactory, LlmFactory};
use engine::Mission;
use skills::files::Workspace;
use skills::script::Scripts;
use skills::web::Web;
use uuid::Uuid;

#[test]
fn skills_have_distinct_names_and_the_risky_ones_need_an_approval() {
    let directory = std::env::temp_dir().join(format!("api-test-{}", Uuid::new_v4()));
    let factory = LlmFactory {
        llm: llm::Settings::new(llm::Provider::OpenAi, "gpt-6-luna"),
        others: vec![llm::Settings::new(
            llm::Provider::Anthropic,
            "claude-sonnet-5-6",
        )],
        web_sites: Vec::new(),
        workspace: Workspace::open(&directory).unwrap(),
        scripts: Scripts::new(env!("CARGO_BIN_EXE_api"), &directory),
        web: Web::new(["example.com"]).unwrap(),
    };
    // In dollars per million tokens: 0.10 and 0.50.
    let price = factory.setup().price.unwrap();
    assert_eq!((price.input, price.output), (100_000, 500_000));
    let models = factory.models();
    let ids: Vec<_> = models.iter().map(|it| (&*it.id, it.is_default)).collect();
    let expected = [
        ("openai/gpt-6-luna", true),
        ("anthropic/claude-sonnet-5-6", false),
    ];
    assert_eq!(ids, expected);
    let unknown = factory.brain(Some("openai/unknown"), Box::new(|_| {}));
    assert!(unknown.is_err());
    let skills = factory.skills(&Mission::new(Uuid::new_v4(), "Test").unwrap());
    let _ = std::fs::remove_dir_all(&directory);

    let list: Vec<_> = skills
        .iter()
        .map(|skill| (skill.name(), skill.requires_approval()))
        .collect();
    // A new skill must be added here, after wondering whether it is risky.
    assert_eq!(
        list,
        [
            ("list_files", false),
            ("read_file", false),
            ("create_file", false),
            ("create_pdf", false),
            ("replace_own_file", false),
            ("replace_file", true),
            ("run_script", false),
            ("read_web_page", true),
        ]
    );
}

#[test]
fn scripts_run_in_a_process_that_can_be_stopped() {
    let directory = std::env::temp_dir().join(format!("api-test-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("a.csv"), "x,1\ny,2").unwrap();
    let scripts = Scripts::new(env!("CARGO_BIN_EXE_api"), &directory);
    let run = |scripts: &Scripts, script: &str| {
        let output = scripts.skill().run(script);
        output.map_err(|error| error.to_string())
    };

    let sum = "table('a.csv').reduce((sum, row) => sum + number(row[1]), 0)";
    assert_eq!(run(&scripts, sum).unwrap(), "3");
    assert!(run(&scripts, "missing").unwrap_err().contains("missing"));
    let scripts = scripts.with_timeout(Duration::from_secs(2));
    // The second one can't be interrupted from the inside.
    for endless in ["for (;;) {}", "new Array(4294967295).indexOf(1)"] {
        let start = Instant::now();
        assert!(
            run(&scripts, endless).unwrap_err().contains("stopped"),
            "{endless}"
        );
        assert!(start.elapsed() < Duration::from_secs(10));
    }
    let _ = std::fs::remove_dir_all(&directory);
}
