use engine::{BoxError, Brain, Skill};
use llm::LlmBrain;

use crate::AgentFactory;

/// The agents run in production: their brain is an LLM, chosen as described by
/// [`llm::from_env`].
///
/// Add a skill to [`skills`](AgentFactory::skills) to give it to all agents.
pub struct LlmFactory;

impl AgentFactory for LlmFactory {
    fn brain(&self) -> Result<Box<dyn Brain>, BoxError> {
        Ok(Box::new(LlmBrain::new(llm::from_env()?)))
    }

    fn skills(&self) -> Vec<Box<dyn Skill>> {
        vec![Box::new(Notify)]
    }
}

/// Leaves a message to the human in the logs and in the journal.
struct Notify;

impl Skill for Notify {
    fn name(&self) -> &str {
        "notify"
    }

    fn description(&self) -> &str {
        "Leaves a short message to the human, without waiting for an answer. \
         The input is the message."
    }

    fn requires_approval(&self) -> bool {
        false
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        tracing::info!(message = input, "notification");
        Ok("message left".into())
    }
}
