use engine::{BoxError, Brain, Mission, Skill};
use llm::LlmBrain;
use skills::files::Workspace;
use skills::mail::Mail;
use skills::web::Web;

use crate::AgentFactory;

/// The agents run in production: their brain is an LLM, chosen as described by
/// [`llm::from_env`].
///
/// They all have access to the same files, in the workspace, to the web, and to
/// the same mail account if there is one. Add a skill to [`skills`](AgentFactory::skills) to give it to all agents.
pub struct LlmFactory {
    /// Where agents can read and write files.
    pub workspace: Workspace,
    /// How agents read web pages.
    pub web: Web,
    /// How agents read and send mails, if they can.
    pub mail: Option<Mail>,
}

impl AgentFactory for LlmFactory {
    fn brain(&self) -> Result<Box<dyn Brain>, BoxError> {
        Ok(Box::new(LlmBrain::new(llm::from_env()?)))
    }

    fn skills(&self, mission: &Mission) -> Vec<Box<dyn Skill>> {
        let mut skills = match mission.colleague_id() {
            Some(colleague) => self.workspace.skills(colleague),
            // It does nothing until it has one.
            None => Vec::new(),
        };
        skills.extend(self.web.skills());
        skills.extend(self.mail.iter().flat_map(Mail::skills));
        skills.push(Box::new(Notify));
        skills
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
