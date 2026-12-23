use std::sync::{Mutex, MutexGuard, PoisonError};

use jiff::{SignedDuration, Timestamp};
use protocol::{
    Action, Author, Colleague, Entry, Event, JournalPage, Mission, MissionStatus, Note, State,
};
use uuid::Uuid;

use crate::{Api, Error};

const PAGE: usize = 50;

/// An API with made-up missions, one in each situation that an interface has to
/// show. They are kept in memory, and change only when acted upon.
#[derive(Debug, Default)]
pub struct Demo(Mutex<World>);

#[derive(Debug, Default)]
struct World {
    colleagues: Vec<Colleague>,
    missions: Vec<Simulated>,
}

#[derive(Debug)]
struct Simulated {
    mission: Mission,
    journal: Vec<Entry>,
    notes: Vec<Note>,
}

impl Demo {
    /// Without any colleague nor mission.
    pub fn empty() -> Self {
        Self::default()
    }

    /// With missions in all situations.
    pub fn new() -> Self {
        let mut world = World::default();
        let ada = world.add_colleague("Ada").id;
        let marcel = world.add_colleague("Marcel").id;

        let mission = world.add(ada, "Surveille ma boîte mail et prépare des réponses");
        mission.start();
        mission.log(succeeded("list_mails", "", "3 nouveaux mails"));
        mission.log(succeeded(
            "read_mail",
            "17-42",
            "Bonjour, êtes-vous libre jeudi ?",
        ));
        mission.note("Rendez-vous", "Jamais avant 10 h.", Author::Human);
        mission.note("Dernier mail lu", "17-42", Author::Agent);
        mission.request_approval(
            "send_mail",
            "To: zoe@example.com\nSubject: Re: Jeudi\n\nBonjour Zoé,\n\nJeudi à 10 h me convient.\n\nBonne journée",
        );

        let mission = world.add(marcel, "Prépare le bilan des ventes du trimestre");
        mission.start();
        mission.log(succeeded("list_files", "", "ventes-t3.csv\nventes-t4.csv"));
        mission.ask("Dois-je comparer avec le même trimestre de l'an dernier ?");

        let mission = world.add(ada, "Résume chaque matin l'actualité de Rust");
        mission.start();
        // Several pages of journal.
        for day in 1..=40 {
            let output = format!("Résumé du jour {day} enregistré");
            mission.log(succeeded("create_file", &format!("jour-{day}.md"), &output));
            mission.sleep();
        }

        let mission = world.add(marcel, "Trie les factures du dossier");
        mission.start();
        mission.log(Event::BrainFailed {
            error: "provider answered with status 429".into(),
        });
        mission.sleep();
        mission.mission.running = false;

        let mission = world.add(ada, "Relis la documentation du projet");
        mission.start();
        mission.log(succeeded("read_file", "README.md", "# Le collègue"));
        mission.set(MissionStatus::Paused, State::Inactive);

        world.add(marcel, "Préviens-moi quand le site du client est en panne");

        let mission = world.add(ada, "Renomme les photos de vacances");
        mission.start();
        mission.log(Event::Completed {
            summary: "Les 48 photos sont renommées avec leur date.".into(),
        });
        mission.set(MissionStatus::Completed, State::Inactive);
        mission.mission.running = false;

        Self(Mutex::new(world))
    }

    fn world(&self) -> MutexGuard<'_, World> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl World {
    fn add_colleague(&mut self, name: &str) -> Colleague {
        let colleague = Colleague {
            id: Uuid::new_v4(),
            name: name.into(),
        };
        self.colleagues.push(colleague.clone());
        colleague
    }

    fn add(&mut self, colleague_id: Uuid, objective: &str) -> &mut Simulated {
        self.missions.push(Simulated {
            mission: Mission {
                id: Uuid::new_v4(),
                colleague_id,
                objective: objective.into(),
                status: MissionStatus::Draft,
                state: State::Inactive,
                running: true,
                journal_len: 0,
            },
            journal: Vec::new(),
            notes: Vec::new(),
        });
        self.missions.last_mut().expect("it was just added")
    }

    fn find(&mut self, id: Uuid) -> Result<&mut Simulated, Error> {
        self.missions
            .iter_mut()
            .find(|simulated| simulated.mission.id == id)
            .ok_or_else(|| refused("unknown_mission", "this mission does not exist"))
    }
}

impl Simulated {
    fn log(&mut self, event: Event) {
        self.journal.push(Entry {
            position: self.journal.len(),
            at: Timestamp::now(),
            event,
        });
        self.mission.journal_len = self.journal.len();
    }

    fn set(&mut self, status: MissionStatus, state: State) {
        self.mission.status = status;
        self.mission.state = state;
    }

    fn start(&mut self) {
        self.set(MissionStatus::Active, State::Ready);
    }

    fn sleep(&mut self) {
        let until = Timestamp::now() + SignedDuration::from_hours(1);
        self.log(Event::Slept { until });
        self.mission.state = State::Sleeping { until };
    }

    fn request_approval(&mut self, skill: &str, input: &str) {
        let (skill, input) = (skill.to_owned(), input.to_owned());
        self.mission.state = State::AwaitingApproval {
            request: self.journal.len(),
            skill: skill.clone(),
            input: input.clone(),
        };
        self.log(Event::ApprovalRequested { skill, input });
    }

    fn ask(&mut self, question: &str) {
        self.mission.state = State::AwaitingAnswer {
            request: self.journal.len(),
            question: question.into(),
        };
        self.log(Event::HumanAsked {
            question: question.into(),
        });
    }

    fn note(&mut self, title: &str, text: &str, author: Author) {
        self.notes.retain(|note| note.title != title);
        self.notes.push(Note {
            title: title.into(),
            text: text.into(),
            author,
            updated_at: Timestamp::now(),
        });
        self.notes.sort_by(|a, b| a.title.cmp(&b.title));
    }

    fn act(&mut self, action: Action) -> Result<(), Error> {
        use MissionStatus as S;

        match (action, self.mission.status, self.mission.state.clone()) {
            (Action::Submit, S::Draft, state) => self.set(S::Pending, state),
            (Action::Activate, S::Pending, _) | (Action::Resume, S::Paused, _) => {
                self.start();
                self.sleep();
            }
            (Action::Pause, S::Active, _) => self.set(S::Paused, State::Inactive),
            (Action::Cancel, S::Completed | S::Cancelled, _) => {
                return Err(refused("mission_over", "the mission is over"));
            }
            (Action::Cancel, ..) => {
                self.set(S::Cancelled, State::Inactive);
                self.mission.running = false;
            }
            (
                Action::Approve { request },
                _,
                State::AwaitingApproval {
                    request: pending,
                    skill,
                    input,
                },
            ) if request == pending => {
                self.log(Event::ApprovalGranted {
                    skill: skill.clone(),
                    input: input.clone(),
                });
                self.log(succeeded(&skill, &input, "fait"));
                self.sleep();
            }
            (
                Action::Deny { request, reason },
                _,
                State::AwaitingApproval {
                    request: pending,
                    skill,
                    input,
                },
            ) if request == pending => {
                self.log(Event::ApprovalDenied {
                    skill,
                    input,
                    reason,
                });
                self.sleep();
            }
            (
                Action::Answer { request, answer },
                _,
                State::AwaitingAnswer {
                    request: pending,
                    question,
                },
            ) if request == pending => {
                self.log(Event::HumanAnswered { question, answer });
                self.sleep();
            }
            (Action::Approve { .. } | Action::Deny { .. } | Action::Answer { .. }, ..) => {
                return Err(refused("nothing_pending", "the agent waits for nothing"));
            }
            (Action::SaveNote { title, text }, ..) => {
                if title.trim().is_empty() || text.trim().is_empty() {
                    return Err(refused("invalid_note", "a note needs a title and a text"));
                }
                self.note(title.trim(), text.trim(), Author::Human);
            }
            (Action::DeleteNote { title }, ..) => {
                let len = self.notes.len();
                self.notes.retain(|note| note.title != title);
                if self.notes.len() == len {
                    return Err(refused("unknown_note", "there is no such note"));
                }
            }
            _ => {
                let message = "the mission can't change this way";
                return Err(refused("invalid_transition", message));
            }
        }
        Ok(())
    }
}

fn succeeded(skill: &str, input: &str, output: &str) -> Event {
    Event::SkillSucceeded {
        skill: skill.into(),
        input: input.into(),
        output: output.into(),
    }
}

fn refused(code: &str, message: &str) -> Error {
    Error::Refused {
        code: code.into(),
        message: message.into(),
    }
}

impl Api for Demo {
    fn colleagues(&self) -> Result<Vec<Colleague>, Error> {
        Ok(self.world().colleagues.clone())
    }

    fn create_colleague(&self, name: &str) -> Result<Colleague, Error> {
        if name.trim().is_empty() {
            return Err(refused("invalid_colleague", "a colleague needs a name"));
        }
        Ok(self.world().add_colleague(name))
    }

    fn missions(&self) -> Result<Vec<Mission>, Error> {
        let world = self.world();
        Ok(world.missions.iter().map(|m| m.mission.clone()).collect())
    }

    fn mission(&self, id: Uuid) -> Result<Mission, Error> {
        Ok(self.world().find(id)?.mission.clone())
    }

    fn create_mission(&self, colleague: Uuid, objective: &str) -> Result<Mission, Error> {
        let mut world = self.world();
        if !world.colleagues.iter().any(|c| c.id == colleague) {
            return Err(refused(
                "unknown_colleague",
                "this colleague does not exist",
            ));
        }
        if objective.trim().is_empty() {
            return Err(refused("invalid_mission", "a mission needs an objective"));
        }
        Ok(world.add(colleague, objective).mission.clone())
    }

    fn journal(&self, id: Uuid, from: usize) -> Result<JournalPage, Error> {
        let mut world = self.world();
        let journal = &world.find(id)?.journal;
        let entries: Vec<_> = journal.iter().skip(from).take(PAGE).cloned().collect();
        let end = from + entries.len();
        Ok(JournalPage {
            entries,
            next: (end < journal.len()).then_some(end),
        })
    }

    fn notes(&self, id: Uuid) -> Result<Vec<Note>, Error> {
        Ok(self.world().find(id)?.notes.clone())
    }

    fn act(&self, id: Uuid, action: &Action) -> Result<Mission, Error> {
        let mut world = self.world();
        let simulated = world.find(id)?;
        simulated.act(action.clone())?;
        Ok(simulated.mission.clone())
    }
}
