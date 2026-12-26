//! Which language models agents rely on. Each colleague has its usual one, and each mission
//! or conversation can have another: the human chooses, at any time.

use engine::{Brain, Mission};
use protocol::Model;
use uuid::Uuid;

use super::budget;
use super::worker::Order;
use super::{ColleagueView, MissionView, Supervisor, SupervisorError, Update, lock, spending};

impl Supervisor {
    /// The models that can be chosen.
    pub fn models(&self) -> Vec<Model> {
        self.factory.models()
    }

    /// Changes the model that a colleague usually relies on, or uses again the one of the
    /// server. It does from its next decision, except in missions that have their own.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownColleague`], [`SupervisorError::UnknownModel`],
    /// [`SupervisorError::UnknownPrice`] if its spending is limited, or
    /// [`SupervisorError::Store`].
    pub fn set_model(
        &self,
        id: Uuid,
        model: Option<&str>,
    ) -> Result<ColleagueView, SupervisorError> {
        let _assigning = lock(&self.assigning);
        self.find_colleague(id)?;
        self.check_model(model)?;
        self.check_price(id, model)?;
        self.store().save_model(id, model)?;

        let mut missions = self.store().missions()?;
        missions.retain(|it| {
            it.mission.colleague_id() == Some(id) && !it.mission.status().is_terminal()
        });
        for overview in missions {
            self.think(&overview.mission, overview.model.as_deref())?;
        }
        self.publish(Update::Everything);
        self.colleague(id)
    }

    /// Changes the model of a mission or a conversation, or uses again the one of its
    /// colleague. This applies from its next decision.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownMission`], [`SupervisorError::MissionOver`],
    /// [`SupervisorError::UnknownModel`], [`SupervisorError::UnknownPrice`] if the spending of
    /// its colleague is limited, or [`SupervisorError::Store`].
    pub fn set_mission_model(
        &self,
        id: Uuid,
        model: Option<&str>,
    ) -> Result<MissionView, SupervisorError> {
        let _assigning = lock(&self.assigning);
        let mission = self.mission(id)?.overview.mission;
        if mission.status().is_terminal() {
            return Err(SupervisorError::MissionOver(mission.status()));
        }
        self.check_model(model)?;
        if let Some(colleague) = mission.colleague_id() {
            let model = self.model_of(&mission, model)?;
            self.check_price(colleague, model.as_deref())?;
        }
        self.store().save_mission_model(id, model)?;
        self.think(&mission, model)?;
        self.publish(Update::Mission { id });
        self.mission(id)
    }

    /// Without waiting: it may be busy for long. An agent that stopped will read its model
    /// when it restarts.
    fn think(&self, mission: &Mission, own: Option<&str>) -> Result<(), SupervisorError> {
        let brain = self.brain(mission, own)?;
        if let Some(worker) = self.workers().get(&mission.id()) {
            drop(worker.handle().send(Order::Think(brain)));
        }
        Ok(())
    }

    /// What decides in a mission, whose own model is `own`.
    pub(super) fn brain(
        &self,
        mission: &Mission,
        own: Option<&str>,
    ) -> Result<Box<dyn Brain>, SupervisorError> {
        let model = self.model_of(mission, own)?;
        let meter = spending::meter(&self.store, mission.id());
        self.factory
            .brain(model.as_deref(), meter)
            .map_err(SupervisorError::Factory)
    }

    /// The model of a mission, whose own one is `own`. `None` for the one of the server, also
    /// used if the chosen ones are no longer available: agents must go on.
    pub(super) fn model_of(
        &self,
        mission: &Mission,
        own: Option<&str>,
    ) -> Result<Option<String>, SupervisorError> {
        let usual = match mission.colleague_id() {
            Some(colleague) => self.store().models()?.remove(&colleague),
            None => None,
        };
        let available = self.models();
        let chosen = own.map(str::to_owned).into_iter().chain(usual);
        for model in chosen {
            if available.iter().any(|it| it.id == model) {
                return Ok(Some(model));
            }
            tracing::warn!(mission = %mission.id(), model, "this model is no longer available");
        }
        Ok(None)
    }

    pub(super) fn check_model(&self, model: Option<&str>) -> Result<(), SupervisorError> {
        match model {
            Some(id) if self.models().iter().all(|it| it.id != id) => {
                Err(SupervisorError::UnknownModel(id.into()))
            }
            _ => Ok(()),
        }
    }

    /// Checks that the limit of a colleague, if any, still has an effect with this model.
    pub(super) fn check_price(
        &self,
        colleague: Uuid,
        model: Option<&str>,
    ) -> Result<(), SupervisorError> {
        let is_limited = self.store().cap(colleague)?.is_some() || self.has_budget()?;
        match is_limited && !self.is_priced(model) {
            true => Err(SupervisorError::UnknownPrice),
            false => Ok(()),
        }
    }

    /// Checks that the budget of all colleagues, if any, still has an effect with this model.
    pub(super) fn check_price_for_all(&self, model: Option<&str>) -> Result<(), SupervisorError> {
        match self.has_budget()? && !self.is_priced(model) {
            true => Err(SupervisorError::UnknownPrice),
            false => Ok(()),
        }
    }

    fn has_budget(&self) -> Result<bool, SupervisorError> {
        Ok(budget::read(&self.store())?.monthly.is_some())
    }

    /// Same as [`check_prices`](Self::check_prices), for all colleagues.
    pub(super) fn check_all_prices(&self) -> Result<(), SupervisorError> {
        let colleagues = self.store().colleagues()?;
        let mut colleagues = colleagues.iter();
        colleagues.try_for_each(|colleague| self.check_prices(colleague.id()))
    }

    /// Checks that the price of all that a colleague relies on is known.
    pub(super) fn check_prices(&self, colleague: Uuid) -> Result<(), SupervisorError> {
        let missions = self.store().missions()?;
        for overview in missions {
            let mission = &overview.mission;
            if mission.colleague_id() == Some(colleague) && !mission.status().is_terminal() {
                let model = self.model_of(mission, overview.model.as_deref())?;
                if !self.is_priced(model.as_deref()) {
                    return Err(SupervisorError::UnknownPrice);
                }
            }
        }
        Ok(())
    }

    fn is_priced(&self, model: Option<&str>) -> bool {
        match model {
            Some(id) => {
                let models = self.models();
                models.iter().any(|it| it.id == id && it.price.is_some())
            }
            None => self.factory.setup().price.is_some(),
        }
    }
}
