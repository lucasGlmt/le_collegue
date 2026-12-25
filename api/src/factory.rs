use std::sync::Arc;

use engine::{BoxError, Brain, Mission, Skill};
use llm::LlmBrain;
use plugins::{Calendar, Github, Mail, Mcp, Plugin, Prometheus, Telegram};
use skills::files::Workspace;
use skills::script::Scripts;
use skills::web::Web;

use protocol::{Model, Price, Setup};
use store::Expense;

use crate::metrics::Measured;
use crate::{AgentFactory, Meter};

/// The agents run in production: their brain is an LLM, by default the one
/// described by [`llm::Settings::from_env`].
///
/// They all have access to the same files, in the workspace, to scripts and to the web. The rest
/// comes from plugins. Add a skill to [`skills`](AgentFactory::skills) to give it to all agents.
pub struct LlmFactory {
    /// The model used by default, and what it costs.
    pub llm: llm::Settings,
    /// The other models that can be chosen.
    pub others: Vec<llm::Settings>,
    /// Where agents can read and write files.
    pub workspace: Workspace,
    /// How agents run scripts.
    pub scripts: Scripts,
    /// How agents read web pages.
    pub web: Web,
    /// The sites that agents read without asking, to tell the human.
    pub web_sites: Vec<String>,
}

impl LlmFactory {
    /// The default one first.
    fn models_settings(&self) -> impl Iterator<Item = &llm::Settings> {
        std::iter::once(&self.llm).chain(&self.others)
    }
}

/// From thousandths of a dollar to millionths.
fn price(llm: &llm::Settings) -> Option<Price> {
    llm.price.map(|price| Price {
        input: price.rates.input * 1_000,
        output: price.rates.output * 1_000,
    })
}

impl AgentFactory for LlmFactory {
    fn brain(&self, model: Option<&str>, mut meter: Meter) -> Result<Box<dyn Brain>, BoxError> {
        let llm = match model {
            Some(id) => (self.models_settings())
                .find(|it| it.id() == id)
                .ok_or_else(|| format!("no model is {id:?}"))?,
            None => &self.llm,
        };
        let measured = Measured::new(llm.connect()?, llm);
        let llm::Settings { model, price, .. } = llm.clone();
        let brain = LlmBrain::new(measured).with_meter(move |usage| {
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

    fn models(&self) -> Vec<Model> {
        let models = self.models_settings().enumerate();
        models
            .map(|(index, it)| Model {
                id: it.id(),
                provider: it.provider.to_string(),
                name: it.name().into(),
                price: price(it),
                is_default: index == 0,
            })
            .collect()
    }

    fn setup(&self) -> Setup {
        Setup {
            provider: self.llm.provider.to_string(),
            model: self.llm.model.clone(),
            price: price(&self.llm),
            web_sites: self.web_sites.clone(),
        }
    }

    fn trust(&self, sites: Vec<String>) {
        self.web.also_trust(sites);
    }

    fn plugins(&self) -> Vec<Arc<dyn Plugin>> {
        vec![
            Arc::new(Telegram),
            Arc::new(Calendar),
            Arc::new(Github),
            Arc::new(Prometheus),
            Arc::new(Mail),
            Arc::new(Mcp),
        ]
    }

    fn file(&self, path: &str) -> Result<Vec<u8>, BoxError> {
        self.workspace.content(path)
    }

    fn workspace(&self) -> Option<Workspace> {
        Some(self.workspace.clone())
    }

    fn skills(&self, mission: &Mission) -> Vec<Box<dyn Skill>> {
        let mut skills = match mission.colleague_id() {
            Some(colleague) => self.workspace.skills(colleague),
            // It does nothing until it has one.
            None => Vec::new(),
        };
        skills.push(self.scripts.skill());
        skills.extend(self.web.skills());
        skills
    }
}
