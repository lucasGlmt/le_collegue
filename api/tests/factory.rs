//! The skills given to agents in production.

use api::{AgentFactory, LlmFactory};
use engine::Mission;
use skills::files::Workspace;
use skills::mail::{Account, Mail};
use skills::web::Web;
use uuid::Uuid;

#[test]
fn skills_have_distinct_names_and_the_risky_ones_need_an_approval() {
    let directory = std::env::temp_dir().join(format!("api-test-{}", Uuid::new_v4()));
    let factory = LlmFactory {
        workspace: Workspace::open(&directory).unwrap(),
        web: Web::new(["example.com"]).unwrap(),
        mail: Some(
            Mail::new(Account {
                address: "ada@example.com".into(),
                user: "ada".into(),
                password: "password".into(),
                imap: "imap.example.com".into(),
                smtp: "smtp.example.com".into(),
            })
            .unwrap(),
        ),
    };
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
            ("replace_own_file", false),
            ("replace_file", true),
            ("read_web_page", true),
            ("read_trusted_page", false),
            ("list_mails", false),
            ("read_mail", false),
            ("send_mail", true),
            ("notify", false),
        ]
    );
}
