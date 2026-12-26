//! What an agent is able to do.

use crate::BoxError;

/// A capability the engine can run on behalf of an agent.
pub trait Skill: Send {
    /// Unique name, used by the brain to pick the skill.
    fn name(&self) -> &str;

    /// Whether it can be used for now. The brain does not see it otherwise.
    fn is_available(&self) -> bool {
        true
    }

    /// What the skill does and what input it expects, written for the brain.
    fn description(&self) -> &str;

    /// Whether a human must approve each run.
    ///
    /// Return `true` for anything sensitive or hard to undo: sending, deleting,
    /// paying...
    fn requires_approval(&self) -> bool;

    /// Whether it only looks at something, and changes nothing anywhere: a
    /// [reviewer](crate::review) can use it too.
    fn is_read_only(&self) -> bool {
        false
    }

    /// Whether a reviewer must be told what it was used on, as a source of the work: true for
    /// what reads something, false for what computes.
    fn is_source(&self) -> bool {
        self.is_read_only()
    }

    /// Whether it may take minutes. Once approved, it is then only run by
    /// [`run_approved`](crate::Engine::run_approved), so that the human does not wait for its
    /// end.
    fn is_long(&self) -> bool {
        false
    }

    /// Whether the human already approved this precise input, so that nobody is
    /// asked again. Only matters if the skill needs an approval.
    fn is_approved(&self, _input: &str) -> bool {
        false
    }

    /// Finds out whether the input makes sense, before a human is asked to approve
    /// it. Nothing is checked by default.
    ///
    /// # Errors
    ///
    /// Why it would fail. The brain is told so, and nobody is asked.
    fn check(&self, _input: &str) -> Result<(), BoxError> {
        Ok(())
    }

    /// Forgets an input that [`check`](Self::check) accepted, as it won't run: the human
    /// refused, or the agent has something else to do. Nothing is done by default.
    fn abandon(&mut self, _input: &str) {}

    /// Runs the skill. This blocks the engine until it returns.
    ///
    /// # Errors
    ///
    /// Any failure. The engine logs it and lets the brain react to it.
    fn run(&mut self, input: &str) -> Result<String, BoxError>;
}

impl<S: Skill + ?Sized> Skill for Box<S> {
    fn name(&self) -> &str {
        (**self).name()
    }

    fn is_available(&self) -> bool {
        (**self).is_available()
    }

    fn description(&self) -> &str {
        (**self).description()
    }

    fn requires_approval(&self) -> bool {
        (**self).requires_approval()
    }

    fn is_read_only(&self) -> bool {
        (**self).is_read_only()
    }

    fn is_source(&self) -> bool {
        (**self).is_source()
    }

    fn is_long(&self) -> bool {
        (**self).is_long()
    }

    fn is_approved(&self, input: &str) -> bool {
        (**self).is_approved(input)
    }

    fn check(&self, input: &str) -> Result<(), BoxError> {
        (**self).check(input)
    }

    fn abandon(&mut self, input: &str) {
        (**self).abandon(input);
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        (**self).run(input)
    }
}

/// Description of an available [`Skill`], as shown to the brain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillInfo {
    /// See [`Skill::name`].
    pub name: String,
    /// See [`Skill::description`].
    pub description: String,
    /// See [`Skill::requires_approval`].
    pub requires_approval: bool,
}
