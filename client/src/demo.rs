use std::collections::{BTreeMap, BTreeSet};
use std::mem;
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, MutexGuard, PoisonError};

use jiff::civil::Time;
use jiff::{SignedDuration, Timestamp, ToSpan, ZonedDateTime};
use protocol::{
    Account, AccountDetails, AccountTool, Action, Administration, Author, AutoLeave, Budget,
    BudgetAlert, Channel, Colleague, ColleagueSpending, CommandOutcome, Computer, DaySpending,
    Delivery, Entry, Event, Folder, GeneralChannel, GeneralMessage, HistoryPage, JournalPage,
    Leave, MAX_ACCOUNT_NAME, MAX_CAP, MAX_IDLE_DAYS, MAX_INSTRUCTIONS, Mission, MissionSpending,
    MissionStatus, Model, NewAccount, Note, Plugin, PluginSetting, PluginStatus, Price, Project,
    Promise, PromiseChange, Report, SettingKind, Setup, Spent, Sprint, State, Step, StepStatus,
    Text, ToolAccess, ToolChoice, Update,
};
use uuid::Uuid;

use crate::demo_files::Files;
use crate::{Api, Error, Updates, check_domain};

/// How many days of spending are detailed.
const DAYS: i32 = 30;

/// After how many days without the human colleagues go on leave, unless told otherwise.
const IDLE_DAYS: u32 = 5;

const PAGE: usize = 50;
const MAX_MESSAGE: usize = 4_000;

/// An API with made-up missions, one in each situation that an interface has to
/// show. They are kept in memory, and change only when acted upon.
#[derive(Debug, Default)]
pub struct Demo(Mutex<World>);

#[derive(Debug, Default)]
struct World {
    members: Vec<Member>,
    missions: Vec<Simulated>,
    general: Vec<GeneralMessage>,
    general_read: Timestamp,
    /// Whether everyone is on leave, as the human did nothing for long.
    is_everyone_away: bool,
    /// After how many days. The outer `None` is the default.
    idle_days: Option<Option<u32>>,
    /// `None` until it is chosen.
    budget: Option<Budget>,
    /// The forbidden commands. `None` for the default ones.
    blocked: Option<Vec<String>>,
    /// The last ones, today being the last.
    days: Vec<Spent>,
    sites: BTreeSet<String>,
    /// Those of all plugins. The id of each one starts with its plugin.
    accounts: Vec<Account>,
    watchers: Vec<Sender<Update>>,
    files: Files,
}

#[derive(Debug)]
struct Member {
    id: Uuid,
    name: String,
    instructions: String,
    round: Option<Time>,
    leave: Option<Leave>,
    model: Option<String>,
    conversation: Simulated,
    read: Timestamp,
    /// Since the start of the month, its missions excluded.
    spent: Spent,
    cap: Option<u64>,
}

impl Member {
    fn unread(&self) -> usize {
        let journal = self.conversation.journal.iter();
        journal
            .filter(|entry| {
                matches!(
                    entry.event,
                    Event::AgentSaid {
                        channel: Channel::Private,
                        ..
                    } | Event::MissionReported { .. }
                ) && !is_sprint(&entry.event)
                    && entry.at > self.read
            })
            .count()
    }

    fn describe(&self) -> Colleague {
        Colleague {
            id: self.id,
            name: self.name.clone(),
            instructions: self.instructions.clone(),
            round: self.round,
            leave: self.leave,
            model: self.model.clone(),
            unread: self.unread(),
            conversation: self.conversation.mission.clone(),
        }
    }
}

#[derive(Debug)]
struct Simulated {
    mission: Mission,
    is_conversation: bool,
    /// What it was doing when its colleague was taken away.
    suspended: Option<State>,
    journal: Vec<Entry>,
    notes: Vec<Note>,
    /// Since the start of the month.
    spent: Spent,
}

impl Demo {
    /// Without any colleague nor mission.
    pub fn empty() -> Self {
        Self::default()
    }

    /// With missions in all situations.
    pub fn new() -> Self {
        let mut world = World::default();
        let ada = world
            .add_colleague(
                "Ada",
                "Tu es mon assistante. Réponds en deux phrases au plus, et vouvoie mes clients.",
            )
            .id;
        let marcel = world
            .add_colleague(
                "Marcel",
                "Tu es comptable. Vérifie chaque chiffre deux fois.",
            )
            .id;
        let zoe = world.add_colleague("Zoé", "").id;
        world.files = Files::new(ada, marcel, zoe);

        world.announce("Bonjour à tous ! Qui peut préparer la réunion de jeudi ?");
        world.announce("Merci ! @Marcel, tu apportes les chiffres ?");

        world.members[0].conversation.mission.model = Some("anthropic/claude-sonnet-5-6".into());
        world.members[0].round = Some(Time::constant(9, 0, 0, 0));
        let conversation = &mut world.members[0].conversation;
        conversation.promise("Préparer l'ordre du jour de jeudi", 26);
        conversation.promise("Relancer le traiteur", -3);
        conversation.note(
            "Style des mails",
            "Des mails courts, qui vont droit au but. Signer « Lucie ».",
            Author::Agent,
        );
        conversation.note(
            "Disponibilités",
            "Jamais de rendez-vous avant 10 h ni le vendredi après-midi.",
            Author::Human,
        );
        conversation.hear(
            "Salut Ada, surveille mes mails et réponds pour jeudi",
            Channel::Private,
        );
        conversation.log(succeeded("list_mails", "", "1 nouveau mail"));
        conversation.say("Zoé Martin demande si tu es libre jeudi. Je te prépare une réponse.");
        conversation.request_approval(
            "send_mail",
            "To: zoe@example.com\nSubject: Re: Jeudi\n\nBonjour Zoé,\n\nJeudi à 10 h me convient.",
        );

        let conversation = &mut world.members[2].conversation;
        conversation.hear("Récupère les actualités", Channel::Private);
        let blog = "https://blog.rust-lang.org";
        for page in [
            blog.to_owned(),
            format!("{blog}\n3500"),
            format!("{blog}/releases"),
        ] {
            conversation.log(succeeded("read_web_page", &page, "Rust 1.96"));
        }

        let conversation = &mut world.members[1].conversation;
        conversation.hear("Tu as fini le bilan des ventes ?", Channel::Private);
        conversation.log(Event::SkillFailed {
            skill: "read_file".into(),
            input: "ventes/decembre.csv".into(),
            error: "No such file or directory (os error 2)".into(),
        });
        conversation.say(
            "Presque : il me manque les chiffres de décembre. Tu les as ?\n\n\
             ```chart\n{\"type\": \"bar\", \"title\": \"Ventes du semestre\", \"unit\": \"€\", \
             \"labels\": [\"Juil.\", \"Août\", \"Sept.\", \"Oct.\", \"Nov.\", \"Déc.\"], \
             \"series\": [{\"name\": \"2025\", \"values\": [8200, 5100, 9400, 9900, 11200, 14800]}, \
             {\"name\": \"2026\", \"values\": [9100, 5600, 10300, 12050, 13400, null]}]}\n```\n\nVoici déjà le bilan provisoire :\n\n\
             ```file\nventes/bilan.pdf\n```",
        );
        conversation.idle();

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
        let question = "Dois-je comparer avec le même trimestre de l'an dernier ?";
        mission.ask(question);
        let report = Report::Asked {
            question: question.into(),
        };
        let event = mission.reported(report);
        world.members[1].conversation.log(event);

        let mission = world.add(zoe, "Résume chaque matin l'actualité de Rust");
        mission.start();
        // Several pages of journal.
        for day in 1..=40 {
            let output = format!("Résumé du jour {day} enregistré");
            mission.log(succeeded("create_file", &format!("jour-{day}.md"), &output));
            mission.sleep();
        }
        let event = mission.reported(Report::Said {
            text: "À la une du [blog de Rust](https://blog.rust-lang.org) :\n\
                   • **crates.io** : l'API `GET /crates` change le 1er février.\n\
                   • **rustup** : la version *1.29.4* est sortie.\n\n\
                   Pour l'installer :\n\n\
                   ```\nrustup self update\n```\n\
                   ![Logo](https://example.com/logo.png)"
                .into(),
        });
        world.members[2].conversation.log(event);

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

        let mission = world.add(marcel, "Compare les offres de trois hébergeurs");
        mission.start();
        mission.log(succeeded("read_page", "https://example.com", "Offres 2027"));
        mission.sleep();
        mission.assign(None);

        // This sprint never ends.
        let mission = world.add(
            zoe,
            "Rédige le rapport annuel à partir du dossier « Bilans »",
        );
        mission.start();
        let event = mission.sprint(&[
            ("Lire les bilans du dossier", StepStatus::Done),
            ("Rédiger le rapport", StepStatus::Done),
            ("Produire le PDF", StepStatus::Active),
            ("Vérifier la mise en page", StepStatus::Pending),
            ("Corriger ce qui doit l'être", StepStatus::Pending),
        ]);
        world.members[2].conversation.log(event);

        // Nor her reply.
        let conversation = &mut world.members[2].conversation;
        conversation.log(Event::HumanSaid {
            text: "Et quoi de neuf côté compilateur ?".into(),
            channel: Channel::Private,
        });
        conversation.mission.state = State::Ready;

        for (member, cost) in world.members.iter_mut().zip([412_000, 38_000, 96_000]) {
            member.spent = spent(cost);
        }
        world.members[0].cap = Some(2_000_000);
        world.members[2].cap = Some(500_000);
        let costs = [
            230_000, 87_000, 371_000, 4_000, 12_000, 0, 55_000, 21_000, 142_000,
        ];
        for (mission, cost) in world.missions.iter_mut().zip(costs) {
            mission.spent = spent(cost);
        }
        // Less at weekends, and more and more.
        let today = ZonedDateTime::now().date();
        world.days = (0..DAYS)
            .map(|day| {
                let date = today.saturating_sub((DAYS - 1 - day).days());
                let is_weekend = date.weekday().to_monday_zero_offset() >= 5;
                let cost = 18_000 + 1_300 * day.unsigned_abs() + 9_000 * (day.unsigned_abs() % 4);
                spent(u64::from(if is_weekend { cost / 6 } else { cost }))
            })
            .collect();

        Self(Mutex::new(world))
    }

    /// Behaves as if the human had done nothing for long: all colleagues go on leave.
    pub fn forget_human(&self) {
        let mut world = self.world();
        world.is_everyone_away = true;
        world.update_leaves();
        world.publish(Update::Everything);
    }

    /// Tells that files or projects changed, if they did.
    fn tell<T>(&self, change: Result<T, Error>) -> Result<T, Error> {
        if change.is_ok() {
            self.world().publish(Update::Everything);
        }
        change
    }

    fn world(&self) -> MutexGuard<'_, World> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl World {
    fn publish(&mut self, update: Update) {
        self.watchers.retain(|watcher| watcher.send(update).is_ok());
    }

    fn add_colleague(&mut self, name: &str, instructions: &str) -> Colleague {
        let id = Uuid::new_v4();
        let objective = format!("Tu es {name}, un collègue de l'humain.");
        let mut conversation = Simulated::new(id, &objective);
        conversation.is_conversation = true;
        conversation.set(MissionStatus::Active, State::Idle);
        let member = Member {
            id,
            name: name.into(),
            instructions: instructions.into(),
            round: None,
            leave: None,
            model: None,
            conversation,
            read: Timestamp::UNIX_EPOCH,
            spent: Spent::default(),
            cap: None,
        };
        let colleague = member.describe();
        self.members.push(member);
        colleague
    }

    fn announce(&mut self, text: &str) -> Delivery {
        let message = GeneralMessage {
            at: Timestamp::now(),
            author: None,
            text: text.into(),
        };
        self.general.push(message.clone());

        let is_named = |member: &Member| protocol::mentions(text, &member.name);
        let is_for_all = !self.members.iter().any(is_named);
        let mut recipients = Vec::new();
        for member in &mut self.members {
            if member.leave.is_some()
                || member.conversation.mission.status != MissionStatus::Active
                || !(is_for_all || is_named(member))
            {
                continue;
            }
            let reply = member.conversation.hear(text, Channel::General);
            recipients.push(member.id);
            self.general.extend(reply.map(|text| GeneralMessage {
                at: Timestamp::now(),
                author: Some(member.id),
                text,
            }));
        }
        Delivery {
            message,
            recipients,
        }
    }

    fn add(&mut self, colleague_id: Uuid, objective: &str) -> &mut Simulated {
        self.missions.push(Simulated::new(colleague_id, objective));
        self.missions.last_mut().expect("it was just added")
    }

    fn member(&mut self, id: Uuid) -> Result<&mut Member, Error> {
        let mut members = self.members.iter_mut();
        members
            .find(|member| member.id == id)
            .ok_or_else(|| refused("unknown_colleague", "this colleague does not exist"))
    }

    fn budget_alert(&self) -> Option<BudgetAlert> {
        let budget = self.budget?;
        let monthly = budget.monthly?;
        let members = self.members.iter().map(|member| member.spent.cost);
        let missions = self.missions.iter().map(|mission| mission.spent.cost);
        let spent = members.chain(missions).sum::<u64>();
        let share = u64::from(budget.alert.unwrap_or(100));
        (spent * 100 >= monthly * share).then_some(BudgetAlert { spent, monthly })
    }

    /// Ends the leave of everyone, except those that the human sent there.
    fn call_everyone_back(&mut self) {
        self.is_everyone_away = false;
        self.update_leaves();
    }

    /// Tells the missions whether their colleague is on leave.
    fn update_leaves(&mut self) {
        let everyone = self.is_everyone_away;
        let mut away = Vec::new();
        for member in &mut self.members {
            let is_away = everyone || member.leave.is_some();
            member.conversation.mission.away = is_away;
            away.extend(is_away.then_some(member.id));
        }
        for simulated in &mut self.missions {
            let colleague = simulated.mission.colleague_id;
            let is_away = colleague.is_some_and(|id| away.contains(&id));
            simulated.mission.away = is_away && !simulated.is_over();
        }
    }

    fn accounts_of(&self, plugin: &str) -> Vec<Account> {
        let accounts = self.accounts.iter();
        let own = accounts.filter(|account| plugin_of(&account.id) == plugin);
        own.cloned().collect()
    }

    /// Checks that this is an account, or a plugin.
    fn check_account(&self, id: &str) -> Result<(), Error> {
        match self.accounts.iter().any(|account| account.id == id) {
            true => Ok(()),
            false => check_plugin(id),
        }
    }

    /// Checks that no other account of the plugin has this name.
    fn check_account_name(&self, plugin: &str, id: Option<&str>, name: &str) -> Result<(), Error> {
        let accounts = self.accounts_of(plugin);
        let mut others = accounts.iter().filter(|a| Some(a.id.as_str()) != id);
        let is_taken = others.any(|other| other.name.to_lowercase() == name.to_lowercase());
        if is_taken || name.chars().count() > MAX_ACCOUNT_NAME {
            return Err(refused("invalid_account", "invalid account"));
        }
        Ok(())
    }

    fn find(&mut self, id: Uuid) -> Result<&mut Simulated, Error> {
        let conversations = self.members.iter_mut().map(|m| &mut m.conversation);
        self.missions
            .iter_mut()
            .chain(conversations)
            .find(|simulated| simulated.mission.id == id)
            .ok_or_else(|| refused("unknown_mission", "this mission does not exist"))
    }
}

fn is_sprint(event: &Event) -> bool {
    matches!(
        event,
        Event::MissionReported {
            report: Report::Sprint { .. },
            ..
        }
    )
}

impl Simulated {
    fn new(colleague_id: Uuid, objective: &str) -> Self {
        Self {
            mission: Mission {
                id: Uuid::new_v4(),
                colleague_id: Some(colleague_id),
                objective: objective.into(),
                status: MissionStatus::Draft,
                state: State::Inactive,
                running: true,
                away: false,
                journal_len: 0,
                sprint: None,
                promises: Vec::new(),
                model: None,
            },
            is_conversation: false,
            suspended: None,
            journal: Vec::new(),
            notes: Vec::new(),
            spent: Spent::default(),
        }
    }

    /// Gets a message, and replies unless the agent can't now: like real ones,
    /// it reads it later if an approval is pending or the mission not active.
    fn hear(&mut self, text: &str, channel: Channel) -> Option<String> {
        self.log(Event::HumanSaid {
            text: text.into(),
            channel,
        });
        if self.mission.away
            || self.mission.status != MissionStatus::Active
            || matches!(
                self.mission.state,
                State::AwaitingApproval { .. } | State::Unassigned
            )
        {
            return None;
        }
        // Enough to try it: real agents understand any wording.
        if self.is_conversation
            && channel == Channel::Private
            && text.to_lowercase().starts_with("chaque")
        {
            self.request_approval("create_mission", text);
            return None;
        }
        if self.is_conversation && channel == Channel::Private && text.starts_with("https://") {
            self.request_approval("read_web_page", text);
            return None;
        }

        let reply = "Bien reçu, je m'en occupe.".to_owned();
        self.log(Event::AgentSaid {
            text: reply.clone(),
            channel,
        });
        self.rest();
        Some(reply)
    }

    /// Promises something to do in this many hours, or that is late if it is negative.
    fn promise(&mut self, title: &str, hours: i64) {
        self.log(Event::PromiseChanged {
            title: title.into(),
            change: PromiseChange::Made,
        });
        self.mission.promises.push(Promise {
            title: title.into(),
            due: Timestamp::now() + SignedDuration::from_hours(hours),
        });
    }

    fn say(&mut self, text: &str) {
        self.log(Event::AgentSaid {
            text: text.into(),
            channel: Channel::Private,
        });
    }

    /// What the conversation of its colleague shows.
    fn reported(&self, report: Report) -> Event {
        Event::MissionReported {
            mission: self.mission.id,
            objective: self.mission.objective.clone(),
            report,
        }
    }

    /// Works on a sprint. Returns what the conversation of its colleague shows.
    fn sprint(&mut self, steps: &[(&str, StepStatus)]) -> Event {
        let steps = steps.iter().map(|(title, status)| Step {
            title: (*title).into(),
            status: *status,
        });
        let sprint = Sprint {
            number: self.journal.len(),
            steps: steps.collect(),
        };
        self.log(Event::SprintChanged {
            sprint: sprint.clone(),
        });
        self.mission.sprint = Some(sprint.clone());
        self.reported(Report::Sprint { sprint })
    }

    fn idle(&mut self) {
        self.log(Event::Idled);
        self.mission.state = State::Idle;
    }

    fn rest(&mut self) {
        if self.is_conversation {
            self.idle();
        } else {
            self.sleep();
        }
    }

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

    fn is_over(&self) -> bool {
        matches!(
            self.mission.status,
            MissionStatus::Completed | MissionStatus::Cancelled
        )
    }

    /// Without a colleague, an active mission does nothing.
    fn suspend(&mut self) {
        if self.mission.colleague_id.is_none()
            && self.mission.status == MissionStatus::Active
            && self.mission.state != State::Unassigned
        {
            let state = mem::replace(&mut self.mission.state, State::Unassigned);
            self.suspended = Some(state);
        }
    }

    fn assign(&mut self, colleague: Option<(Uuid, String)>) {
        let id = colleague.as_ref().map(|(id, _)| *id);
        if id == self.mission.colleague_id {
            return;
        }
        self.mission.colleague_id = id;
        self.log(match colleague {
            Some((_, colleague)) => Event::Assigned { colleague },
            None => Event::Unassigned,
        });

        if self.mission.state == State::Unassigned {
            self.mission.state = self.suspended.take().unwrap_or(State::Ready);
        }
        // It has to ask again.
        if matches!(self.mission.state, State::AwaitingApproval { .. }) {
            self.mission.state = State::Ready;
        }
        if id.is_some() && self.mission.state == State::Ready {
            self.rest();
        }
        self.suspend();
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
            (Action::Cancel, ..) if self.is_conversation => {
                return Err(refused("invalid_transition", "can't cancel a conversation"));
            }
            (Action::Submit, S::Draft, state) => self.set(S::Pending, state),
            (Action::Activate, S::Pending, _) | (Action::Resume, S::Paused, _) => {
                self.start();
                if self.mission.colleague_id.is_some() {
                    self.rest();
                }
            }
            (Action::Pause, S::Active, _) => self.set(S::Paused, State::Inactive),
            (Action::Cancel, S::Completed | S::Cancelled, _) => {
                return Err(refused("mission_over", "the mission is over"));
            }
            (Action::Cancel, ..) => {
                self.set(S::Cancelled, State::Inactive);
                self.mission.sprint = None;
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
                self.rest();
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
                self.rest();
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
                self.rest();
            }
            (Action::Approve { .. } | Action::Deny { .. } | Action::Answer { .. }, ..) => {
                return Err(refused("nothing_pending", "the agent waits for nothing"));
            }
            (Action::Say { text }, status, _) => {
                if matches!(status, S::Completed | S::Cancelled) {
                    return Err(refused("mission_over", "the mission is over"));
                }
                check_message(&text)?;
                self.hear(&text, Channel::Private);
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
        self.suspend();
        Ok(())
    }
}

/// Made-up requests for a cost.
fn spent(cost: u64) -> Spent {
    Spent {
        cost,
        requests: cost.div_ceil(450),
        unpriced: 0,
    }
}

fn check_message(text: &str) -> Result<(), Error> {
    if text.trim().is_empty() || text.chars().count() > MAX_MESSAGE {
        let message = "a message must have between 1 and 4000 characters";
        return Err(refused("invalid_message", message));
    }
    Ok(())
}

fn check_instructions(instructions: &str) -> Result<(), Error> {
    if instructions.chars().count() > MAX_INSTRUCTIONS {
        return Err(refused(
            "invalid_colleague",
            "the instructions are too long",
        ));
    }
    Ok(())
}

fn succeeded(skill: &str, input: &str, output: &str) -> Event {
    Event::SkillSucceeded {
        skill: skill.into(),
        input: input.into(),
        output: output.into(),
    }
}

pub(crate) fn refused(code: &str, message: &str) -> Error {
    Error::Refused {
        code: code.into(),
        message: message.into(),
    }
}

impl Api for Demo {
    fn file(&self, path: &str) -> Result<Vec<u8>, Error> {
        let content = self.world().files.content(path);
        content.ok_or_else(|| refused("unknown_file", "can't read this file"))
    }

    fn folder(&self, path: &str) -> Result<Folder, Error> {
        let folder = self.world().files.folder(path);
        folder.ok_or_else(|| refused("unknown_folder", "can't read this folder"))
    }

    fn projects(&self) -> Result<Vec<Project>, Error> {
        Ok(self.world().files.projects())
    }

    fn project_history(&self, id: Uuid, from: usize) -> Result<HistoryPage, Error> {
        let history = self.world().files.history(id, from);
        history.ok_or_else(|| refused("unknown_project", "unknown project"))
    }

    fn create_project(&self, name: &str) -> Result<Project, Error> {
        let created = self.world().files.create_project(name);
        self.tell(created)
    }

    fn rename_project(&self, id: Uuid, name: &str) -> Result<Project, Error> {
        let renamed = self.world().files.rename_project(id, name);
        self.tell(renamed)
    }

    fn delete_project(&self, id: Uuid, with_files: bool) -> Result<(), Error> {
        let deleted = self.world().files.delete_project(id, with_files);
        self.tell(deleted)
    }

    fn save_file(&self, path: &str, content: &[u8], replace: bool) -> Result<(), Error> {
        let saved = self.world().files.save(path, content, replace);
        self.tell(saved)
    }

    fn create_folder(&self, path: &str) -> Result<(), Error> {
        let created = self.world().files.create_folder(path);
        self.tell(created)
    }

    fn move_file(&self, from: &str, to: &str) -> Result<(), Error> {
        let moved = self.world().files.rename(from, to);
        self.tell(moved)
    }

    fn delete_file(&self, path: &str) -> Result<(), Error> {
        let deleted = self.world().files.delete(path);
        self.tell(deleted)
    }

    fn colleagues(&self) -> Result<Vec<Colleague>, Error> {
        Ok(self.world().members.iter().map(Member::describe).collect())
    }

    fn version(&self) -> Result<String, Error> {
        Ok(crate::VERSION.into())
    }

    fn models(&self) -> Result<Vec<Model>, Error> {
        Ok(models())
    }

    fn set_model(&self, colleague: Uuid, model: Option<&str>) -> Result<Colleague, Error> {
        let mut world = self.world();
        let member = world.member(colleague)?;
        check_model(model)?;
        member.model = model.map(str::to_owned);
        let colleague = member.describe();
        world.publish(Update::Everything);
        Ok(colleague)
    }

    fn set_mission_model(&self, id: Uuid, model: Option<&str>) -> Result<Mission, Error> {
        let mut world = self.world();
        let simulated = world.find(id)?;
        if simulated.is_over() {
            return Err(refused("mission_over", "the mission is over"));
        }
        check_model(model)?;
        simulated.mission.model = model.map(str::to_owned);
        let mission = simulated.mission.clone();
        world.publish(Update::Mission { id });
        Ok(mission)
    }

    fn create_colleague(
        &self,
        name: &str,
        instructions: &str,
        model: Option<&str>,
    ) -> Result<Colleague, Error> {
        if name.trim().is_empty() {
            return Err(refused("invalid_colleague", "a colleague needs a name"));
        }
        check_instructions(instructions)?;
        check_model(model)?;
        let mut world = self.world();
        let id = world.add_colleague(name, instructions).id;
        let member = world.member(id)?;
        member.model = model.map(str::to_owned);
        let colleague = member.describe();
        world.publish(Update::Everything);
        Ok(colleague)
    }

    fn instruct(&self, id: Uuid, instructions: &str) -> Result<Colleague, Error> {
        let mut world = self.world();
        let member = world.member(id)?;
        check_instructions(instructions)?;
        member.instructions = instructions.into();
        let colleague = member.describe();
        world.publish(Update::Everything);
        Ok(colleague)
    }

    fn set_round(&self, id: Uuid, at: Option<Time>) -> Result<Colleague, Error> {
        let mut world = self.world();
        let member = world.member(id)?;
        member.round = at.map(|at| Time::constant(at.hour(), at.minute(), 0, 0));
        let colleague = member.describe();
        world.publish(Update::Everything);
        Ok(colleague)
    }

    fn set_leave(&self, id: Uuid, leave: Option<Leave>) -> Result<Colleague, Error> {
        let mut world = self.world();
        world.member(id)?;
        let today = ZonedDateTime::now().date();
        if leave.is_some_and(|leave| leave.back.is_some_and(|back| back <= today)) {
            return Err(refused("invalid_leave", "it would already be back"));
        }
        world.member(id)?.leave = leave;
        world.update_leaves();
        let colleague = world.member(id)?.describe();
        world.publish(Update::Everything);
        Ok(colleague)
    }

    fn delete_colleague(&self, id: Uuid) -> Result<(), Error> {
        let mut world = self.world();
        world.member(id)?;
        world.members.retain(|member| member.id != id);
        for colleagues in world
            .accounts
            .iter_mut()
            .filter_map(|a| a.colleagues.as_mut())
        {
            colleagues.retain(|colleague| *colleague != id);
        }
        world.general.retain(|message| message.author != Some(id));
        for simulated in &mut world.missions {
            if simulated.mission.colleague_id != Some(id) {
                continue;
            }
            if simulated.is_over() {
                simulated.mission.colleague_id = None;
            } else {
                simulated.assign(None);
            }
        }
        world.publish(Update::Everything);
        Ok(())
    }

    fn missions(&self) -> Result<Vec<Mission>, Error> {
        let world = self.world();
        Ok(world.missions.iter().map(|m| m.mission.clone()).collect())
    }

    fn mission(&self, id: Uuid) -> Result<Mission, Error> {
        Ok(self.world().find(id)?.mission.clone())
    }

    fn create_mission(
        &self,
        colleague: Uuid,
        objective: &str,
        model: Option<&str>,
    ) -> Result<Mission, Error> {
        let mut world = self.world();
        world.member(colleague)?;
        if objective.trim().is_empty() {
            return Err(refused("invalid_mission", "a mission needs an objective"));
        }
        check_model(model)?;
        let simulated = world.add(colleague, objective);
        simulated.mission.model = model.map(str::to_owned);
        let id = simulated.mission.id;
        world.update_leaves();
        let mission = world.find(id)?.mission.clone();
        world.publish(Update::Everything);
        Ok(mission)
    }

    fn assign(&self, id: Uuid, colleague: Option<Uuid>) -> Result<Mission, Error> {
        let mut world = self.world();
        let colleague = colleague
            .map(|id| world.member(id).map(|member| (id, member.name.clone())))
            .transpose()?;
        let simulated = world.find(id)?;
        if simulated.is_conversation {
            let message = "can't reassign a conversation";
            return Err(refused("invalid_transition", message));
        }
        if simulated.is_over() {
            return Err(refused("mission_over", "the mission is over"));
        }
        simulated.assign(colleague);
        world.update_leaves();
        let mission = world.find(id)?.mission.clone();
        world.publish(Update::Mission { id });
        Ok(mission)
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

    fn general(&self) -> Result<Vec<GeneralMessage>, Error> {
        let world = self.world();
        let start = world.general.len().saturating_sub(PAGE);
        Ok(world.general[start..].to_vec())
    }

    fn general_channel(&self) -> Result<GeneralChannel, Error> {
        let world = self.world();
        let is_unread =
            |message: &&GeneralMessage| message.author.is_some() && message.at > world.general_read;
        Ok(GeneralChannel {
            unread: world.general.iter().filter(is_unread).count(),
            away: world.is_everyone_away,
            budget: world.budget_alert(),
        })
    }

    fn mark_general_read(&self, until: Timestamp) -> Result<(), Error> {
        let mut world = self.world();
        world.general_read = world.general_read.max(until.min(Timestamp::now()));
        world.publish(Update::General);
        Ok(())
    }

    fn mark_read(&self, colleague: Uuid, until: Timestamp) -> Result<(), Error> {
        let mut world = self.world();
        let member = world.member(colleague)?;
        member.read = member.read.max(until.min(Timestamp::now()));
        let id = member.conversation.mission.id;
        world.publish(Update::Mission { id });
        Ok(())
    }

    fn announce(&self, text: &str) -> Result<Delivery, Error> {
        check_message(text)?;
        let mut world = self.world();
        world.call_everyone_back();
        let delivery = world.announce(text);
        world.publish(Update::Everything);
        Ok(delivery)
    }

    fn administration(&self) -> Result<Administration, Error> {
        let world = self.world();
        let mut month = Spent::default();
        let mut add = |spent: Spent| {
            month.cost += spent.cost;
            month.requests += spent.requests;
        };
        let mut colleagues: Vec<_> = Vec::new();
        for member in &world.members {
            let mut spent = member.spent;
            for mission in &world.missions {
                if mission.mission.colleague_id == Some(member.id) {
                    spent.cost += mission.spent.cost;
                    spent.requests += mission.spent.requests;
                }
            }
            add(spent);
            colleagues.push(ColleagueSpending {
                colleague_id: Some(member.id),
                spent,
                cap: member.cap,
            });
        }
        let mut missions: Vec<_> = world
            .missions
            .iter()
            .filter(|simulated| simulated.spent.requests > 0)
            .map(|simulated| MissionSpending {
                mission_id: simulated.mission.id,
                objective: simulated.mission.objective.clone(),
                spent: simulated.spent,
            })
            .collect();
        missions.sort_by_key(|mission| std::cmp::Reverse(mission.spent.cost));

        let today = ZonedDateTime::now().date();
        let days = (0..DAYS)
            .map(|day| DaySpending {
                date: today.saturating_sub((DAYS - 1 - day).days()),
                spent: usize::try_from(day)
                    .ok()
                    .and_then(|day| world.days.get(day).copied())
                    .unwrap_or_default(),
            })
            .collect();
        Ok(Administration {
            version: env!("CARGO_PKG_VERSION").into(),
            sites: world.sites.iter().cloned().collect(),
            auto_leave: Some(AutoLeave {
                days: world.idle_days.unwrap_or(Some(IDLE_DAYS)),
            }),
            plugins: vec![
                telegram(world.accounts_of("telegram")),
                calendar(world.accounts_of("google-calendar")),
                github(world.accounts_of("github")),
                prometheus(world.accounts_of("prometheus")),
                mail(world.accounts_of("mail")),
                mcp(world.accounts_of("mcp")),
            ],
            setup: Setup {
                provider: "openai".into(),
                model: "gpt-6-luna".into(),
                price: Some(Price {
                    input: 100_000,
                    output: 500_000,
                }),
                web_sites: vec!["rust-lang.org".into(), "lemonde.fr".into()],
            },
            blocked_commands: Some(world.blocked.clone().unwrap_or_else(|| {
                let commands = protocol::BLOCKED_COMMANDS.iter();
                commands.map(|&command| command.to_owned()).collect()
            })),
            budget: Some(world.budget.unwrap_or(Budget {
                monthly: None,
                alert: Some(80),
            })),
            month,
            days,
            colleagues,
            missions,
        })
    }

    fn set_auto_leave(&self, days: Option<u32>) -> Result<(), Error> {
        if days.is_some_and(|days| !(1..=MAX_IDLE_DAYS).contains(&days)) {
            return Err(refused("invalid_idle_days", "invalid number of days"));
        }
        let mut world = self.world();
        world.idle_days = Some(days);
        world.publish(Update::Everything);
        Ok(())
    }

    fn set_budget(&self, budget: Budget) -> Result<(), Error> {
        if budget.alert.is_some_and(|alert| !(1..=99).contains(&alert)) {
            return Err(refused("invalid_budget", "invalid percentage"));
        }
        let mut world = self.world();
        world.budget = Some(Budget {
            monthly: budget.monthly.map(|monthly| monthly.min(MAX_CAP)),
            ..budget
        });
        world.publish(Update::Everything);
        Ok(())
    }

    fn block_commands(&self, commands: &[String]) -> Result<(), Error> {
        let Some(commands) = protocol::blocked_commands(commands) else {
            return Err(refused("invalid_blocked_commands", "invalid command"));
        };
        let mut world = self.world();
        world.blocked = Some(commands);
        world.publish(Update::Everything);
        Ok(())
    }

    /// Nothing is ever run in the demo.
    fn offer_computer(&self, _: Uuid, _: &Computer) -> Result<(), Error> {
        Ok(())
    }

    fn withdraw_computer(&self, _: Uuid) -> Result<(), Error> {
        Ok(())
    }

    fn claim_command(&self, _: Uuid, _: &str) -> Result<Option<Uuid>, Error> {
        Ok(None)
    }

    fn finish_command(&self, _: Uuid, _: &CommandOutcome) -> Result<(), Error> {
        Err(refused("unknown_command", "nobody waits for this command"))
    }

    fn set_cap(&self, colleague: Uuid, monthly: Option<u64>) -> Result<(), Error> {
        let mut world = self.world();
        world.member(colleague)?.cap = monthly.map(|cap| cap.min(MAX_CAP));
        world.publish(Update::Everything);
        Ok(())
    }

    fn trust_site(&self, domain: &str) -> Result<(), Error> {
        check_domain(domain)?;
        let mut world = self.world();
        world.sites.insert(domain.to_lowercase());
        world.publish(Update::Everything);
        Ok(())
    }

    fn distrust_site(&self, domain: &str) -> Result<(), Error> {
        check_domain(domain)?;
        let mut world = self.world();
        world.sites.remove(&domain.to_lowercase());
        world.publish(Update::Everything);
        Ok(())
    }

    fn set_up_plugin(&self, id: &str, values: &BTreeMap<String, String>) -> Result<(), Error> {
        let mut world = self.world();
        world.check_account(id)?;
        if id == "mcp" {
            return Err(refused("invalid_account", "invalid account"));
        }
        check_settings(plugin_of(id), values)?;
        if world.accounts.iter().all(|account| account.id != id) {
            world.accounts.push(Account {
                id: id.into(),
                name: String::new(),
                colleagues: None,
                status: set_up_status(id),
                tools: Vec::new(),
            });
        }
        world.publish(Update::Everything);
        Ok(())
    }

    fn add_account(&self, plugin: &str, new: &NewAccount) -> Result<(), Error> {
        check_plugin(plugin)?;
        let name = new.name.trim();
        let slug = name
            .to_lowercase()
            .replace(|c: char| !c.is_ascii_alphanumeric(), "_");
        let id = format!("{plugin}__{slug}");
        let mut world = self.world();
        if name.is_empty() || plugin == "telegram" {
            return Err(refused("invalid_account", "invalid account"));
        }
        check_settings(plugin, &new.values)?;
        world.check_account_name(plugin, None, name)?;
        world.accounts.push(Account {
            id,
            name: name.into(),
            colleagues: None,
            status: set_up_status(plugin),
            tools: match plugin {
                "mcp" => tools(),
                _ => Vec::new(),
            },
        });
        world.publish(Update::Everything);
        Ok(())
    }

    fn change_account(&self, id: &str, new: &AccountDetails) -> Result<(), Error> {
        let mut world = self.world();
        if world.accounts.iter().all(|account| account.id != id) {
            return Err(refused("unknown_plugin", "there is no such plugin"));
        }
        if id == "telegram" {
            return Err(refused("invalid_account", "invalid account"));
        }
        for colleague in new.colleagues.iter().flatten() {
            world.member(*colleague)?;
        }
        let name = new.name.trim();
        world.check_account_name(plugin_of(id), Some(id), name)?;
        if let Some(account) = world.accounts.iter_mut().find(|account| account.id == id) {
            account.name = name.into();
            account.colleagues.clone_from(&new.colleagues);
        }
        world.publish(Update::Everything);
        Ok(())
    }

    fn choose_tools(&self, id: &str, new: &ToolChoice) -> Result<(), Error> {
        let mut world = self.world();
        let account = world.accounts.iter_mut().find(|account| account.id == id);
        let account =
            account.ok_or_else(|| refused("unknown_plugin", "there is no such plugin"))?;
        let is_known = |name: &String| account.tools.iter().any(|tool| tool.name == *name);
        if !new.tools.keys().all(is_known) {
            return Err(refused("invalid_settings", "invalid settings"));
        }
        for tool in &mut account.tools {
            tool.access = new.tools.get(&tool.name).copied().unwrap_or_default();
        }
        world.publish(Update::Everything);
        Ok(())
    }

    fn remove_plugin(&self, id: &str) -> Result<(), Error> {
        let mut world = self.world();
        world.check_account(id)?;
        world.accounts.retain(|account| account.id != id);
        world.publish(Update::Everything);
        Ok(())
    }

    /// Only a value with a colon, as real ones have, is accepted.
    fn test_plugin(&self, id: &str, values: &BTreeMap<String, String>) -> Result<Text, Error> {
        let world = self.world();
        world.check_account(id)?;
        let plugin = plugin_of(id);
        if values.is_empty() && world.accounts.iter().any(|account| account.id == id) {
            return Ok(works(plugin));
        }
        check_settings(plugin, values)?;
        if matches!(plugin, "google-calendar" | "github" | "mail" | "mcp")
            || values.values().all(|value| value.contains(':'))
        {
            return Ok(works(plugin));
        }
        Err(Error::Plugin(match plugin {
            "prometheus" => text("invalid address", "adresse invalide"),
            _ => text(
                "Telegram rejected the bot token",
                "clé du bot refusée par Telegram",
            ),
        }))
    }

    fn updates(&self) -> Result<Updates, Error> {
        let (watcher, updates) = mpsc::channel();
        self.world().watchers.push(watcher);
        Ok(Box::new(std::iter::once(Update::Everything).chain(updates)))
    }

    fn act(&self, id: Uuid, action: &Action) -> Result<Mission, Error> {
        let mut world = self.world();
        world.find(id)?;
        // What lets agents work, unlike what stops them.
        let is_call = matches!(
            action,
            Action::Say { .. }
                | Action::Answer { .. }
                | Action::Approve { .. }
                | Action::Deny { .. }
                | Action::Activate
                | Action::Resume
        );
        if is_call && world.is_everyone_away {
            world.call_everyone_back();
            world.publish(Update::Everything);
        }
        let simulated = world.find(id)?;
        let before = simulated.mission.clone();
        simulated.act(action.clone())?;
        let mission = simulated.mission.clone();
        if let (
            Action::Approve { .. },
            Some(colleague),
            State::AwaitingApproval { skill, input, .. },
        ) = (action, before.colleague_id, before.state)
            && skill == "create_mission"
        {
            let created = world.add(colleague, &input);
            created.start();
            created.sleep();
            world.publish(Update::Everything);
        }
        world.publish(Update::Mission { id });
        Ok(mission)
    }
}

fn text(english: &str, french: &str) -> Text {
    Text::untranslated(english).with("fr", french)
}

/// What a test says.
fn works(id: &str) -> Text {
    match id {
        "google-calendar" => text(
            "Access to the calendar \"Demo\"",
            "Accès à l'agenda « Démo »",
        ),
        "mcp" => text("Connected, 3 tools offered", "Connecté, 3 outils proposés"),
        "mail" => text("Connected to the mailbox", "Connecté à la boîte"),
        "github" => text("Access to me/my-app", "Accès à moi/mon-app"),
        "prometheus" => text("Prometheus 3.8.1 is responding", "Prometheus 3.8.1 répond"),
        _ => text("@demo_bot is responding.", "@demo_bot répond."),
    }
}

/// What an account of MCP offers.
/// Some of those that a server offers.
fn models() -> Vec<Model> {
    // Prices are in thousandths of a dollar.
    [
        ("openai", "gpt-6-luna", "GPT-6 Luna", 100, 500),
        ("openai", "gpt-6.2-sol", "GPT-6.2 Sol", 2_000, 10_000),
        (
            "mistral",
            "mistral-large-4-0",
            "Mistral Large 4",
            700,
            2_100,
        ),
        (
            "anthropic",
            "claude-haiku-5-5",
            "Claude Haiku 5.5",
            100,
            500,
        ),
        (
            "anthropic",
            "claude-sonnet-5-6",
            "Claude Sonnet 5.6",
            2_000,
            10_000,
        ),
        (
            "anthropic",
            "claude-opus-5-6",
            "Claude Opus 5.6",
            4_000,
            20_000,
        ),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (provider, model, name, input, output))| Model {
        id: format!("{provider}/{model}"),
        provider: provider.into(),
        name: name.into(),
        price: Some(Price {
            input: input * 1_000,
            output: output * 1_000,
        }),
        is_default: index == 0,
    })
    .collect()
}

fn check_model(model: Option<&str>) -> Result<(), Error> {
    match model {
        Some(id) if models().iter().all(|it| it.id != id) => {
            Err(refused("unknown_model", "this model is not available"))
        }
        _ => Ok(()),
    }
}

fn tools() -> Vec<AccountTool> {
    [
        ("list_issues", "Lists the issues of a repository."),
        ("create_issue", "Creates an issue in a repository."),
        ("send_report", "Sends the weekly report to the team."),
    ]
    .map(|(name, description)| AccountTool {
        name: name.into(),
        description: description.into(),
        access: ToolAccess::Off,
    })
    .into()
}

fn mcp(accounts: Vec<Account>) -> Plugin {
    Plugin {
        id: "mcp".into(),
        name: "MCP".into(),
        description: text(
            "Your colleagues use the tools of another service, such as n8n or GitHub.",
            "Vos collègues utilisent les outils d'un autre service, comme n8n ou GitHub.",
        ),
        hosts: Vec::new(),
        settings: vec![
            PluginSetting {
                key: "url".into(),
                label: text("Address of the MCP server", "Adresse du serveur MCP"),
                help: text(
                    "For example https://api.githubcopilot.com/mcp/",
                    "Par exemple https://api.githubcopilot.com/mcp/",
                ),
                kind: SettingKind::Text,
                is_optional: false,
            },
            PluginSetting {
                key: "token".into(),
                label: text("Token", "Jeton"),
                help: text(
                    "Sent to the server as “Bearer”.",
                    "Envoyé au serveur comme « Bearer ».",
                ),
                kind: SettingKind::Secret,
                is_optional: true,
            },
        ],
        status: first_status(&accounts),
        has_many: true,
        has_choice: true,
        accounts,
    }
}

fn mail(accounts: Vec<Account>) -> Plugin {
    let setting = |key: &str, en: &str, fr: &str, help: Text| PluginSetting {
        key: key.into(),
        label: text(en, fr),
        help,
        kind: match key {
            "password" => SettingKind::Secret,
            _ => SettingKind::Text,
        },
        is_optional: key == "user",
    };
    Plugin {
        id: "mail".into(),
        name: "E-mail".into(),
        description: text(
            "Your colleagues read your emails, and send some with your approval.",
            "Vos collègues lisent vos e-mails et en envoient avec votre accord.",
        ),
        hosts: Vec::new(),
        settings: vec![
            setting(
                "address",
                "Email address",
                "Adresse e-mail",
                text(
                    "Emails are sent from this address.",
                    "Les e-mails sont envoyés depuis cette adresse.",
                ),
            ),
            setting(
                "password",
                "Password",
                "Mot de passe",
                text(
                    "Gmail requires an app password.",
                    "Gmail exige un mot de passe d'application.",
                ),
            ),
            setting(
                "imap",
                "Incoming server (IMAP)",
                "Serveur de réception (IMAP)",
                text("For example imap.gmail.com", "Par exemple imap.gmail.com"),
            ),
            setting(
                "smtp",
                "Outgoing server (SMTP)",
                "Serveur d'envoi (SMTP)",
                text("For example smtp.gmail.com", "Par exemple smtp.gmail.com"),
            ),
            setting(
                "user",
                "Username",
                "Identifiant",
                text(
                    "If it is not the address.",
                    "S'il est différent de l'adresse.",
                ),
            ),
        ],
        status: first_status(&accounts),
        has_many: true,
        has_choice: false,
        accounts,
    }
}

fn github(accounts: Vec<Account>) -> Plugin {
    Plugin {
        id: "github".into(),
        name: "GitHub".into(),
        description: text(
            "Your colleagues follow your repositories, read issues, code and CI, and write with your approval.",
            "Vos collègues suivent vos dépôts, lisent issues, code et CI, et écrivent avec votre accord.",
        ),
        hosts: vec!["api.github.com".into()],
        settings: vec![
            PluginSetting {
                key: "repositories".into(),
                label: text("Repositories", "Dépôts"),
                help: text(
                    "For example me/my-app, me/my-site (10 at most). The others can't be reached.",
                    "Par exemple moi/mon-app, moi/mon-site (10 au plus). Les autres restent inaccessibles.",
                ),
                kind: SettingKind::Text,
                is_optional: false,
            },
            PluginSetting {
                key: "token".into(),
                label: text("Access token", "Jeton d'accès"),
                help: text(
                    "A token with limited rights, created in Settings > Developer settings > Fine-grained tokens.",
                    "Un jeton à droits limités, créé dans Settings > Developer settings > Fine-grained tokens.",
                ),
                kind: SettingKind::Secret,
                is_optional: false,
            },
        ],
        status: first_status(&accounts),
        has_many: true,
        has_choice: false,
        accounts,
    }
}

fn prometheus(accounts: Vec<Account>) -> Plugin {
    Plugin {
        id: "prometheus".into(),
        name: "Prometheus".into(),
        description: text(
            "Your colleagues read your metrics and react to alerts.",
            "Vos collègues consultent vos métriques et réagissent aux alertes.",
        ),
        hosts: Vec::new(),
        settings: vec![PluginSetting {
            key: "url".into(),
            label: text("Prometheus address", "Adresse de Prometheus"),
            help: text(
                "For example http://10.0.0.1:9090",
                "Par exemple http://10.0.0.1:9090",
            ),
            kind: SettingKind::Text,
            is_optional: false,
        }],
        status: first_status(&accounts),
        has_many: true,
        has_choice: false,
        accounts,
    }
}

fn calendar(accounts: Vec<Account>) -> Plugin {
    Plugin {
        id: "google-calendar".into(),
        name: "Google Calendar".into(),
        description: text(
            "Your colleagues read your calendar, and add events with your approval.",
            "Vos collègues consultent votre agenda et y ajoutent des événements avec votre accord.",
        ),
        hosts: vec!["www.googleapis.com".into(), "oauth2.googleapis.com".into()],
        settings: vec![
            PluginSetting {
                key: "calendar".into(),
                label: text("Calendar address", "Adresse de l'agenda"),
                help: text(
                    "Your Gmail address, for your main calendar.",
                    "Votre adresse Gmail, pour votre agenda principal.",
                ),
                kind: SettingKind::Text,
                is_optional: false,
            },
            PluginSetting {
                key: "key".into(),
                label: text("Service account key", "Clé du compte de service"),
                help: text(
                    "The content of the JSON file downloaded from Google Cloud.",
                    "Le contenu du fichier JSON téléchargé depuis Google Cloud.",
                ),
                kind: SettingKind::Secret,
                is_optional: false,
            },
        ],
        status: first_status(&accounts),
        has_many: true,
        has_choice: false,
        accounts,
    }
}

fn telegram(accounts: Vec<Account>) -> Plugin {
    Plugin {
        id: "telegram".into(),
        name: "Telegram".into(),
        description: text(
            "Your colleagues in a conversation with your bot.",
            "Vos collègues dans une conversation avec votre bot.",
        ),
        hosts: vec!["api.telegram.org".into()],
        settings: vec![PluginSetting {
            key: "token".into(),
            label: text("Bot token", "Clé du bot"),
            help: text(
                "Send /newbot to @BotFather on Telegram to get it.",
                "Envoyez /newbot à @BotFather sur Telegram pour l'obtenir.",
            ),
            kind: SettingKind::Secret,
            is_optional: false,
        }],
        status: first_status(&accounts),
        has_many: false,
        has_choice: false,
        accounts,
    }
}

fn first_status(accounts: &[Account]) -> PluginStatus {
    let first = accounts.first();
    first.map_or(PluginStatus::Off, |account| account.status.clone())
}

/// The status of an account once its settings are filled in.
fn set_up_status(plugin: &str) -> PluginStatus {
    match plugin {
        "telegram" => PluginStatus::ToLink {
            text: text(
                "Open @demo_bot and press Start",
                "Ouvrez @demo_bot et appuyez sur Démarrer",
            ),
            url: "https://t.me/demo_bot?start=demo".into(),
        },
        _ => PluginStatus::On {
            text: works(plugin),
        },
    }
}

fn plugin_of(account: &str) -> &str {
    account.split("__").next().unwrap_or_default()
}

fn check_plugin(id: &str) -> Result<(), Error> {
    match id {
        "telegram" | "google-calendar" | "github" | "prometheus" | "mail" | "mcp" => Ok(()),
        _ => Err(refused("unknown_plugin", "there is no such plugin")),
    }
}

fn check_settings(id: &str, values: &BTreeMap<String, String>) -> Result<(), Error> {
    check_plugin(id)?;
    let keys: &[&str] = match id {
        "google-calendar" => &["calendar", "key"],
        "github" => &["repositories", "token"],
        "prometheus" | "mcp" => &["url"],
        "mail" => &["address", "password", "imap", "smtp"],
        _ => &["token"],
    };
    let is_filled = |key: &&str| {
        values
            .get(*key)
            .is_some_and(|value| !value.trim().is_empty())
    };
    if !keys.iter().all(is_filled)
        || values.keys().any(|key| {
            !keys.contains(&key.as_str())
                && !matches!((id, key.as_str()), ("mail", "user") | ("mcp", "token"))
        })
    {
        return Err(refused("invalid_settings", "invalid settings"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_are_unread_until_marked() {
        let demo = Demo::new();
        let marcel = demo.colleagues().unwrap()[1].clone();
        let start = (marcel.unread, demo.general_unread().unwrap());
        assert_eq!(start, (3, 4));
        demo.mark_read(marcel.id, Timestamp::now()).unwrap();
        demo.mark_general_read(Timestamp::now()).unwrap();
        assert_eq!(demo.colleagues().unwrap()[1].unread, 0);
        assert_eq!(demo.general_unread().unwrap(), 0);
    }
}
