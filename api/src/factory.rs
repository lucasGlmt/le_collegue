use std::sync::Arc;

use engine::{BoxError, Brain, Mission, Skill, Watch, review::Document};
use llm::LlmBrain;
use plugins::{Calendar, Plugin, Prometheus, Telegram};
use skills::files::Workspace;
use skills::mail::Mail;
use skills::web::Web;

use protocol::{Price, Setup};
use store::Expense;

use crate::{AgentFactory, Meter};

/// The agents run in production: their brain is an LLM, chosen as described by
/// [`llm::Settings::from_env`].
///
/// They all have access to the same files, in the workspace, to the web, and to
/// the same mail account if there is one. Add a skill to [`skills`](AgentFactory::skills) to give it to all agents.
pub struct LlmFactory {
    /// The model, and what it costs.
    pub llm: llm::Settings,
    /// Where agents can read and write files.
    pub workspace: Workspace,
    /// How agents read web pages.
    pub web: Web,
    /// How agents read and send mails, if they can.
    pub mail: Option<Mail>,
    /// The sites that agents read without asking, to tell the human.
    pub web_sites: Vec<String>,
    /// The address of the mail account, to tell the human.
    pub mail_address: Option<String>,
}

impl AgentFactory for LlmFactory {
    fn brain(&self, mut meter: Meter) -> Result<Box<dyn Brain>, BoxError> {
        let llm::Settings { model, price, .. } = self.llm.clone();
        let brain = LlmBrain::new(self.llm.connect()?).with_meter(move |usage| {
            meter(Expense {
                model: model.clone(),
                input: usage.input + usage.cache_writes,
                cached_input: usage.cached_input,
                output: usage.output,
                cost: price.map(|price| price.cost(usage)),
            });
        });
        Ok(Box::new(brain))
    }

    fn setup(&self) -> Setup {
        Setup {
            provider: self.llm.provider.to_string(),
            model: self.llm.model.clone(),
            // From thousandths of a dollar to millionths.
            price: self.llm.price.map(|price| Price {
                input: price.rates.input * 1_000,
                output: price.rates.output * 1_000,
            }),
            web_sites: self.web_sites.clone(),
            mail: self.mail_address.clone(),
        }
    }

    fn trust(&self, sites: Vec<String>) {
        self.web.also_trust(sites);
    }

    fn watches(&self) -> Vec<Arc<dyn Watch>> {
        self.mail.iter().map(Mail::watch).collect()
    }

    fn plugins(&self) -> Vec<Arc<dyn Plugin>> {
        vec![Arc::new(Telegram), Arc::new(Calendar), Arc::new(Prometheus)]
    }

    fn file(&self, path: &str) -> Result<Vec<u8>, BoxError> {
        self.workspace.content(path)
    }

    fn document(&self, path: &str) -> Result<Document, BoxError> {
        self.workspace.document(path)
    }

    fn skills(&self, mission: &Mission) -> Vec<Box<dyn Skill>> {
        let mut skills = match mission.colleague_id() {
            Some(colleague) => self.workspace.skills(colleague),
            // It does nothing until it has one.
            None => Vec::new(),
        };
        skills.extend(self.web.skills());
        skills.extend(self.mail.iter().flat_map(Mail::skills));
        skills
    }
}
