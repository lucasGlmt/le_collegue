//! The steps of a long task, followed by the human while it is done.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Most steps of a [`Sprint`].
pub const MAX_STEPS: usize = 12;
/// Longest title of a [`Step`], in characters. Longer ones are cut.
pub const MAX_STEP: usize = 100;

/// Why a sprint can't change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SprintError {
    /// There is no step left to do, or too many.
    #[error("a sprint must have between 1 and {MAX_STEPS} steps")]
    InvalidSteps,
    /// Nothing is being done.
    #[error("no sprint is running")]
    NotRunning,
}

/// Where a [`Step`] stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    /// Not started.
    Pending,
    /// Being done.
    Active,
    /// Done.
    Done,
    /// Given up before its end.
    Stopped,
}

/// A part of a [`Sprint`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// What it consists of, for the human.
    pub title: String,
    /// Where it stands.
    pub status: StepStatus,
}

/// A task cut into steps, done one after the other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sprint {
    number: usize,
    steps: Vec<Step>,
}

impl Sprint {
    /// Starts the first of these steps. Blank ones are ignored. `number` tells this
    /// sprint from the others of the mission.
    ///
    /// # Errors
    ///
    /// [`SprintError::InvalidSteps`].
    pub fn new(number: usize, steps: &[String]) -> Result<Self, SprintError> {
        let mut sprint = Self {
            number,
            steps: Vec::new(),
        };
        sprint.replan(steps)?;
        Ok(sprint)
    }

    /// Replaces the steps that are not done, and starts the first of them.
    ///
    /// # Errors
    ///
    /// [`SprintError::InvalidSteps`]. Nothing is then changed.
    pub fn replan(&mut self, steps: &[String]) -> Result<(), SprintError> {
        let is_done = |step: &&Step| step.status == StepStatus::Done;
        let mut all: Vec<_> = self.steps.iter().filter(is_done).cloned().collect();
        let done = all.len();
        let titles = steps.iter().map(|title| title.trim());
        all.extend(titles.filter(|title| !title.is_empty()).map(|title| Step {
            title: title.chars().take(MAX_STEP).collect(),
            status: StepStatus::Pending,
        }));
        if all.len() == done || all.len() > MAX_STEPS {
            return Err(SprintError::InvalidSteps);
        }
        all[done].status = StepStatus::Active;
        self.steps = all;
        Ok(())
    }

    /// Ends the current step, and starts the next one if any.
    ///
    /// # Errors
    ///
    /// [`SprintError::NotRunning`].
    pub fn finish_step(&mut self) -> Result<(), SprintError> {
        let current = self.current().ok_or(SprintError::NotRunning)?;
        self.steps[current].status = StepStatus::Done;
        if let Some(next) = self.steps.get_mut(current + 1) {
            next.status = StepStatus::Active;
        }
        Ok(())
    }

    /// Gives up the current step and those after.
    ///
    /// # Errors
    ///
    /// [`SprintError::NotRunning`].
    pub fn stop(&mut self) -> Result<(), SprintError> {
        let current = self.current().ok_or(SprintError::NotRunning)?;
        self.steps[current].status = StepStatus::Stopped;
        Ok(())
    }

    /// Position of the step being done. `None` once the sprint is over.
    pub fn current(&self) -> Option<usize> {
        let mut steps = self.steps.iter();
        steps.position(|step| step.status == StepStatus::Active)
    }

    /// Whether a step is being done.
    pub fn is_running(&self) -> bool {
        self.current().is_some()
    }

    /// Tells it from the other sprints of the mission.
    pub fn number(&self) -> usize {
        self.number
    }

    /// In the order in which they are done.
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(titles: &[&str]) -> Vec<String> {
        titles.iter().map(|title| (*title).to_owned()).collect()
    }

    fn statuses(sprint: &Sprint) -> String {
        let steps = sprint.steps().iter().map(|step| match step.status {
            StepStatus::Pending => '.',
            StepStatus::Active => '>',
            StepStatus::Done => 'x',
            StepStatus::Stopped => '!',
        });
        steps.collect()
    }

    #[test]
    fn steps_are_done_one_after_the_other() {
        let mut sprint = Sprint::new(3, &titles(&["Read", " ", " Write "])).unwrap();
        assert_eq!((sprint.number(), statuses(&sprint).as_str()), (3, ">."));
        assert_eq!(sprint.steps()[1].title, "Write");
        sprint.finish_step().unwrap();
        assert_eq!(statuses(&sprint), "x>");
        // What is done stays, whatever the plan becomes.
        sprint.replan(&titles(&["Draw", "Send"])).unwrap();
        assert_eq!(statuses(&sprint), "x>.");
        assert_eq!(sprint.steps()[1].title, "Draw");
        sprint.finish_step().unwrap();
        sprint.finish_step().unwrap();
        assert_eq!(
            (statuses(&sprint).as_str(), sprint.is_running()),
            ("xxx", false)
        );
        assert_eq!(sprint.finish_step(), Err(SprintError::NotRunning));
        assert_eq!(sprint.stop(), Err(SprintError::NotRunning));
    }

    #[test]
    fn what_is_left_is_given_up() {
        let mut sprint = Sprint::new(0, &titles(&["a", "b", "c"])).unwrap();
        sprint.finish_step().unwrap();
        sprint.stop().unwrap();
        assert_eq!(
            (statuses(&sprint).as_str(), sprint.is_running()),
            ("x!.", false)
        );
    }

    #[test]
    fn plans_are_limited() {
        assert_eq!(Sprint::new(0, &[]), Err(SprintError::InvalidSteps));
        assert_eq!(
            Sprint::new(0, &titles(&[" "])),
            Err(SprintError::InvalidSteps)
        );
        let many = vec!["a".to_owned(); MAX_STEPS];
        let mut sprint = Sprint::new(0, &many).unwrap();
        sprint.finish_step().unwrap();
        let before = sprint.clone();
        assert_eq!(sprint.replan(&many), Err(SprintError::InvalidSteps));
        assert_eq!(sprint, before);
        let long = Sprint::new(0, &["é".repeat(500)]).unwrap();
        assert_eq!(long.steps()[0].title.chars().count(), MAX_STEP);
    }
}
