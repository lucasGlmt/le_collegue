//! An agent that sorts an inbox every two hours, on a simulated clock.
//!
//! Run it with `cargo run -p engine --example inbox`.

use std::time::{Duration, SystemTime};

use engine::{BoxError, Brain, Colleague, Context, Decision, Engine, Event, Mission, Skill, State};

/// Pretends to sort emails: a real skill would call a mail server.
struct SortInbox;

impl Skill for SortInbox {
    fn name(&self) -> &str {
        "sort_inbox"
    }

    fn description(&self) -> &str {
        "Sorts new emails into folders. Takes no input."
    }

    fn requires_approval(&self) -> bool {
        false
    }

    fn run(&mut self, _input: &str) -> Result<String, BoxError> {
        Ok("12 emails sorted".into())
    }
}

/// Hard-coded rules, where a real agent would ask an LLM: sort, sleep two
/// hours, and stop after three rounds.
struct Rules;

impl Brain for Rules {
    fn decide(&mut self, context: &Context<'_>) -> Result<Decision, BoxError> {
        let rounds = context
            .journal
            .iter()
            .filter(|entry| matches!(entry.event, Event::SkillSucceeded { .. }))
            .count();
        let just_sorted = matches!(
            context.journal.last().map(|entry| &entry.event),
            Some(Event::SkillSucceeded { .. })
        );

        Ok(if !just_sorted {
            Decision::UseSkill {
                skill: "sort_inbox".into(),
                input: String::new(),
            }
        } else if rounds < 3 {
            Decision::SleepUntil(context.now + Duration::from_secs(2 * 3600))
        } else {
            Decision::Complete {
                summary: format!("inbox sorted {rounds} times"),
            }
        })
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ada = Colleague::new("Ada")?;
    let mut mission = Mission::new(ada.id(), "Keep the inbox sorted")?;
    mission.submit()?;
    mission.activate()?;
    let mut engine = Engine::new(mission, Rules)?.with_skill(SortInbox)?;

    // A real program would wait until each wake-up; here we jump to it.
    let start = SystemTime::now();
    let mut now = start;
    while let State::Sleeping { until } = engine.tick(now) {
        now = until;
    }

    for entry in engine.journal() {
        let hours = entry.at.duration_since(start)?.as_secs() / 3600;
        match &entry.event {
            Event::SkillSucceeded { skill, output, .. } => println!("+{hours}h {skill}: {output}"),
            Event::Slept { .. } => println!("+{hours}h sleeping"),
            Event::Completed { summary } => println!("+{hours}h done: {summary}"),
            other => println!("+{hours}h {other:?}"),
        }
    }
    Ok(())
}
