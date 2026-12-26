//! The thread of an agent.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

use engine::{Brain, Colleague, Engine, Report, Skill, State};
use store::StoreError;
use uuid::Uuid;

use super::{Action, SupervisorError};

/// Longest wait before looking at the clock again: timers may stop while the
/// computer sleeps, or the clock be changed.
const MAX_WAIT: Duration = Duration::from_secs(30);

type ActionResult = Result<(), SupervisorError>;

/// What a worker can be asked.
pub(super) enum Order {
    Act(Action),
    /// Tells the agent what changed about its colleague.
    Introduce(Colleague),
    /// Makes the agent rely on something else to decide.
    Think(Box<dyn Brain>),
    /// Lets the agent act again if its budget allows it now.
    ReconsiderBudget,
    /// Lets the agent act again if it is no longer on leave.
    LookAgain,
    /// Passes on what the human asked in the conversation.
    Request(String),
    /// Adds to a conversation what a mission told the human.
    Report {
        mission: Uuid,
        objective: String,
        report: Report,
    },
    /// Tells what happened outside. It is ignored by the agents that don't follow it.
    Signal {
        name: String,
        text: String,
    },
    /// Lets the agent look by itself at what could help the human, unless it is busy.
    StartRound,
    /// Replaces the objective of the mission.
    Redefine(String),
    /// Gives the mission to a colleague, or to nobody, with what it needs.
    Assign {
        colleague: Option<Colleague>,
        /// `None` to keep the current one.
        brain: Option<Box<dyn Brain>>,
        skills: Vec<Box<dyn Skill>>,
    },
}

impl From<Action> for Order {
    fn from(action: Action) -> Self {
        Self::Act(action)
    }
}

impl Order {
    fn apply(self, engine: &mut Engine, now: SystemTime) -> ActionResult {
        match self {
            Self::Act(action) => action.apply(engine, now),
            Self::Introduce(colleague) => {
                engine.introduce(colleague);
                Ok(())
            }
            Self::Think(brain) => {
                engine.replace_brain(brain);
                Ok(())
            }
            Self::ReconsiderBudget => {
                engine.reconsider_budget();
                Ok(())
            }
            // It is done before each step.
            Self::LookAgain => Ok(()),
            Self::Request(text) => Ok(engine.request(now, text)?),
            Self::Report {
                mission,
                objective,
                report,
            } => {
                engine.report(now, mission, objective, report);
                Ok(())
            }
            Self::Signal { name, text } => {
                engine.signal(now, &name, text);
                Ok(())
            }
            Self::StartRound => {
                engine.start_round(now);
                Ok(())
            }
            Self::Redefine(objective) => Ok(engine.redefine(now, objective)?),
            Self::Assign {
                colleague,
                brain,
                skills,
            } => {
                engine.replace_skills(skills)?;
                engine.assign(now, colleague.as_ref())?;
                if let Some(brain) = brain {
                    engine.replace_brain(brain);
                }
                Ok(())
            }
        }
    }
}

struct Command {
    order: Order,
    reply: Sender<ActionResult>,
}

pub(super) struct Worker {
    commands: Sender<Command>,
    thread: JoinHandle<()>,
}

/// Sends orders to a worker.
pub(super) struct Handle(Sender<Command>);

impl Handle {
    /// Waits for the order to be done and saved. `None` if the worker stopped.
    pub(super) fn perform(&self, order: impl Into<Order>) -> Option<ActionResult> {
        self.send(order).recv().ok()
    }

    /// Same as [`perform`](Self::perform), without waiting. The receiver fails if
    /// the worker stopped.
    pub(super) fn send(&self, order: impl Into<Order>) -> Receiver<ActionResult> {
        let (reply, result) = mpsc::channel();
        // If this fails, so does the receiver: `reply` is dropped.
        let order = order.into();
        let _ = self.0.send(Command { order, reply });
        result
    }
}

impl Worker {
    /// Runs the engine in a new thread, calling `save` each time it changes. It
    /// stops once the mission is over, or if it can't be saved. The agent decides nothing
    /// while `is_away`, but still follows orders.
    pub(super) fn spawn(
        engine: Engine,
        save: impl FnMut(&Engine) -> Result<(), StoreError> + Send + 'static,
        is_away: impl Fn(&Engine) -> bool + Send + 'static,
    ) -> Self {
        let (commands, receiver) = mpsc::channel();
        let id = engine.mission().id();
        let thread = thread::spawn(move || {
            if let Err(error) = run(engine, save, is_away, &receiver) {
                tracing::error!(mission = %id, %error, "agent stopped: it can't be saved");
            }
        });
        Self { commands, thread }
    }

    pub(super) fn handle(&self) -> Handle {
        Handle(self.commands.clone())
    }

    pub(super) fn is_running(&self) -> bool {
        !self.thread.is_finished()
    }

    /// Asks the thread to stop after its current step.
    pub(super) fn stop(self) -> JoinHandle<()> {
        self.thread
    }
}

/// Why a tick was interrupted.
enum Interruption {
    Unsaved(StoreError),
    Command(Command),
    /// The agent is now on leave.
    Away,
    Stop,
}

fn run(
    mut engine: Engine,
    mut save: impl FnMut(&Engine) -> Result<(), StoreError>,
    is_away: impl Fn(&Engine) -> bool,
    commands: &Receiver<Command>,
) -> Result<(), StoreError> {
    loop {
        if is_away(&engine) {
            if engine.mission().status().is_terminal() {
                return Ok(());
            }
            match commands.recv_timeout(MAX_WAIT) {
                Ok(command) => follow(command, &mut engine, &mut save)?,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
            continue;
        }

        // Commands are looked at after each step, not to wait for a whole tick.
        let tick = engine.tick_with(SystemTime::now(), |engine| {
            save(engine).map_err(Interruption::Unsaved)?;
            match commands.try_recv() {
                Ok(command) => Err(Interruption::Command(command)),
                Err(TryRecvError::Disconnected) => Err(Interruption::Stop),
                Err(TryRecvError::Empty) if is_away(engine) => Err(Interruption::Away),
                Err(TryRecvError::Empty) => Ok(()),
            }
        });

        let command = match tick {
            Ok(State::Inactive(status)) if status.is_terminal() => return Ok(()),
            Ok(state) => match wait(&state, commands) {
                Ok(command) => command,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            },
            Err(Interruption::Command(command)) => command,
            Err(Interruption::Away) => continue,
            Err(Interruption::Stop) => return Ok(()),
            Err(Interruption::Unsaved(error)) => return Err(error),
        };

        // It came between the last save and now. Without a reply, the sender looks at
        // the mission, and finds that it is over.
        if engine.mission().status().is_terminal() {
            return Ok(());
        }
        follow(command, &mut engine, &mut save)?;
    }
}

/// Follows an order, saves what it changed and replies.
fn follow(
    command: Command,
    engine: &mut Engine,
    save: &mut impl FnMut(&Engine) -> Result<(), StoreError>,
) -> Result<(), StoreError> {
    // Nothing to save: this is sent to all agents.
    if let Order::Signal { name, .. } = &command.order
        && !engine.followed().contains(name)
    {
        return Ok(());
    }

    let result = command.order.apply(engine, SystemTime::now());
    if result.is_ok() {
        // Without a reply, the sender knows that the agent stopped.
        save(engine)?;
    }
    // The sender may be gone: this is not our problem.
    let _ = command.reply.send(result);
    // Now that everyone knows that it is approved.
    if engine.run_approved(SystemTime::now()) {
        save(engine)?;
    }
    Ok(())
}

/// Waits for a command, or for the time to act.
fn wait(state: &State, commands: &Receiver<Command>) -> Result<Command, RecvTimeoutError> {
    let timeout = match state {
        State::Ready => Duration::ZERO,
        State::Sleeping { until } => until
            .duration_since(SystemTime::now())
            .unwrap_or_default()
            .min(MAX_WAIT),
        State::Idle
        | State::AwaitingApproval { .. }
        | State::AwaitingAnswer { .. }
        | State::Unassigned
        | State::Inactive(_) => {
            return commands.recv().map_err(|_| RecvTimeoutError::Disconnected);
        }
    };
    commands.recv_timeout(timeout)
}

#[cfg(test)]
mod tests {
    use engine::{BoxError, Brain, Context, Decision, Mission};

    use super::*;

    struct Complete;

    impl Brain for Complete {
        fn decide(&mut self, _: &Context<'_>) -> Result<Decision, BoxError> {
            Ok(Decision::Complete {
                summary: "Done".into(),
            })
        }
    }

    #[test]
    fn order_sent_while_the_mission_ends_is_not_done() {
        let mut mission = Mission::new(Uuid::new_v4(), "Test").unwrap();
        mission.submit().unwrap();
        mission.activate().unwrap();
        let engine = Engine::new(mission, Complete).unwrap();

        let (commands, receiver) = mpsc::channel();
        let handle = Handle(commands);
        let mut results = Vec::new();
        let save = |engine: &Engine| {
            // Others see the end from now on, but the thread still runs.
            if engine.mission().status().is_terminal() {
                results.push(handle.send(Action::SaveNote {
                    title: "Late".into(),
                    text: "Too late".into(),
                }));
            }
            Ok(())
        };
        run(engine, save, |_| false, &receiver).unwrap();
        drop(receiver);

        assert_eq!(results.len(), 1, "saved again after the end");
        assert!(results[0].recv().is_err(), "the order was done");
    }
}
