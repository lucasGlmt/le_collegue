use std::mem;
use std::sync::Arc;

use client::{Api, Error};
use gpui::{Context, Entity, EventEmitter, Task};
use jiff::{SignedDuration, Timestamp};
use protocol::{
    Action, Channel, Colleague, Entry, Event, GeneralMessage, Mission, Report, Sprint, State,
    Update,
};
use uuid::Uuid;

use super::{Live, Missions, ask, is_working, trust};
use crate::computer::Approved;

/// How much of a journal is read at once.
const JOURNAL_LEN: usize = 200;
/// How long a reply is expected in the general channel.
const MAX_WAIT: SignedDuration = SignedDuration::from_mins(5);

/// Where messages are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    /// To all colleagues.
    General,
    /// To one of them, in its conversation.
    Private { colleague: Uuid, conversation: Uuid },
}

impl Place {
    /// The channel of a colleague.
    pub fn private(colleague: &Colleague) -> Self {
        Self::Private {
            colleague: colleague.id,
            conversation: colleague.conversation.id,
        }
    }
}

/// The messages of a channel, kept up to date.
pub struct Thread {
    api: Arc<dyn Api>,
    place: Place,
    /// `None` until it is known.
    content: Option<Content>,
    lines: Vec<Line>,
    outbox: Vec<Outgoing>,
    error: Option<Error>,
    is_acting: bool,
    is_loading_older: bool,
    /// Time of the last message marked as read.
    read_until: Option<Timestamp>,
    wake: async_channel::Sender<()>,
    /// Stops when dropped.
    _refresh: Task<()>,
}

enum Content {
    General(Vec<GeneralMessage>),
    Private {
        mission: Box<Mission>,
        /// Without gap, but older ones may exist.
        entries: Vec<Entry>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Message {
        /// The colleague who wrote it, or `None` for the human.
        author: Option<Uuid>,
        /// `None` while it is being sent.
        at: Option<Timestamp>,
        text: String,
    },
    /// What a mission of the colleague says.
    Report {
        author: Uuid,
        at: Timestamp,
        mission: Uuid,
        objective: String,
        report: Report,
    },
    /// The steps of a long task, as they are now.
    Sprint {
        author: Uuid,
        /// When it started.
        at: Timestamp,
        /// The mission that does it and its objective, or `None` for the conversation
        /// itself.
        mission: Option<(Uuid, String)>,
        sprint: Sprint,
    },
    /// Something else that the agent did, or the same thing several times in a row.
    Activity(Vec<Entry>),
}

/// A message of the human, until it is seen in the channel.
struct Outgoing {
    text: String,
    /// When sending started.
    since: Option<Timestamp>,
    is_sent: bool,
}

/// Emitted with messages that could not be sent, not to lose them.
pub struct Unsent(pub String);

impl EventEmitter<Unsent> for Thread {}

/// Emitted when what the human did went wrong.
#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    /// The message was not sent, or the action not done.
    Failed(Error),
    /// Nobody got the message.
    Unheard,
    /// All colleagues can now read this site.
    Trusted(String),
}

impl EventEmitter<Notice> for Thread {}

impl Thread {
    pub fn new(
        api: Arc<dyn Api>,
        live: &Entity<Live>,
        place: Place,
        cx: &mut Context<Self>,
    ) -> Self {
        // Holds at most one wake-up: enough, as everything is asked again.
        let (wake, woken) = async_channel::bounded(1);
        cx.subscribe(live, move |this, _, update, _| {
            let is_concerned = match (update, place) {
                (Update::Everything, _) | (Update::General, Place::General) => true,
                (Update::Mission { id }, Place::Private { conversation, .. }) => {
                    *id == conversation
                }
                _ => false,
            };
            if is_concerned {
                this.refresh();
            }
        })
        .detach();

        let refresh = cx.spawn(async move |this, cx| {
            while let Ok(content) = this.update(cx, |this, cx| this.fetch(cx)) {
                let content = content.await;
                let updated = this.update(cx, |this, cx| this.apply(content, cx));
                if updated.is_err() || woken.recv().await.is_err() {
                    break;
                }
            }
        });
        Self {
            api,
            place,
            content: None,
            lines: Vec::new(),
            outbox: Vec::new(),
            error: None,
            is_acting: false,
            is_loading_older: false,
            read_until: None,
            wake,
            _refresh: refresh,
        }
    }

    pub fn place(&self) -> Place {
        self.place
    }

    /// Whether messages are known.
    pub fn is_loaded(&self) -> bool {
        self.content.is_some()
    }

    /// Oldest first.
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// The conversation, if it is known and this is a private channel.
    pub fn mission(&self) -> Option<&Mission> {
        match self.content.as_ref()? {
            Content::General(_) => None,
            Content::Private { mission, .. } => Some(mission),
        }
    }

    /// The colleagues that are preparing a reply to the human.
    pub fn replying(&self, missions: &Missions) -> Vec<Uuid> {
        match (&self.content, self.place) {
            (Some(Content::General(messages)), _) => {
                let colleagues = missions.colleagues().iter();
                let busy: Vec<_> = colleagues
                    .filter(|colleague| is_working(&colleague.conversation))
                    .map(|colleague| colleague.id)
                    .collect();
                let names: Vec<_> = missions
                    .colleagues()
                    .iter()
                    .map(|colleague| (colleague.id, colleague.name.as_str()))
                    .collect();
                let mut expected = expected(messages, &names, Timestamp::now());
                expected.retain(|id| busy.contains(id));
                expected
            }
            (Some(Content::Private { mission, entries }), Place::Private { colleague, .. }) => {
                let pending = pending(entries);
                let is_replying = pending.is_unanswered && is_working(mission)
                    || pending
                        .asked
                        .iter()
                        .any(|id| missions.mission(*id).is_some_and(is_working));
                is_replying.then_some(colleague).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    /// Why messages may be outdated.
    pub fn error(&self) -> Option<&Error> {
        self.error.as_ref()
    }

    /// Whether an approval is in progress: others are ignored until it ends.
    pub fn is_acting(&self) -> bool {
        self.is_acting
    }

    /// Whether the beginning of the conversation is not shown.
    pub fn has_older(&self) -> bool {
        !self.is_loading_older && self.first_position().is_some_and(|position| position > 0)
    }

    /// Tells the API that what is shown is read.
    pub fn mark_read(&mut self, cx: &mut Context<Self>) {
        let last = self.lines.iter().rev().find_map(|line| match line {
            Line::Message {
                author: Some(_),
                at,
                ..
            } => *at,
            Line::Report { at, .. } => Some(*at),
            _ => None,
        });
        if last <= self.read_until {
            return;
        }
        let previous = self.read_until;
        self.read_until = last;
        let (Some(until), place) = (last, self.place) else {
            return;
        };

        let marked = ask(&self.api, cx, move |api| match place {
            Place::General => api.mark_general_read(until),
            Place::Private { colleague, .. } => api.mark_read(colleague, until),
        });
        cx.spawn(async move |this, cx| {
            if marked.await.is_err() {
                // Tried again when something changes. This fails if the channel
                // was closed.
                let _ = this.update(cx, |this, _| this.read_until = previous);
            }
        })
        .detach();
    }

    /// Sends a message once the previous ones are.
    pub fn say(&mut self, text: String, cx: &mut Context<Self>) {
        let is_sending = self.outbox.iter().any(|message| !message.is_sent);
        self.outbox.push(Outgoing {
            text,
            since: None,
            is_sent: false,
        });
        self.update_lines();
        cx.notify();
        if !is_sending {
            self.send_next(cx);
        }
    }

    /// Goes on even if the channel is closed meanwhile.
    fn send_next(&mut self, cx: &mut Context<Self>) {
        let Some(message) = self.outbox.iter_mut().find(|message| !message.is_sent) else {
            return;
        };
        message.since = Some(Timestamp::now());

        let text = message.text.clone();
        let place = self.place;
        let heard = ask(&self.api, cx, move |api| match place {
            Place::General => Ok(!api.announce(&text)?.recipients.is_empty()),
            Place::Private { conversation, .. } => {
                api.act(conversation, &Action::Say { text }).map(|_| true)
            }
        });
        cx.spawn(async move |this, cx| {
            let heard = heard.await;
            // Fails if the channel was closed.
            let _ = this.update(cx, |this, cx| this.sent(heard, cx));
        })
        .detach();
    }

    fn sent(&mut self, heard: Result<bool, Error>, cx: &mut Context<Self>) {
        match heard {
            Ok(is_heard) => {
                if !is_heard {
                    cx.emit(Notice::Unheard);
                }
                if let Some(message) = self.outbox.iter_mut().find(|message| !message.is_sent) {
                    message.is_sent = true;
                }
                self.refresh();
                self.send_next(cx);
            }
            Err(error) => {
                cx.emit(Notice::Failed(error));
                let (sent, unsent) = mem::take(&mut self.outbox)
                    .into_iter()
                    .partition(|message| message.is_sent);
                self.outbox = sent;
                let texts: Vec<_> = unsent.into_iter().map(|message| message.text).collect();
                cx.emit(Unsent(texts.join("\n")));
                self.update_lines();
            }
        }
        cx.notify();
    }

    /// Approves or denies what the agent asks.
    pub fn act(&mut self, action: Action, cx: &mut Context<Self>) {
        // As it is shown now, whatever the server says next.
        let approved = self
            .mission()
            .and_then(|mission| Approved::by([&action].into_iter(), mission, cx));
        let own = Arc::clone(&self.api);
        self.perform(None, cx, move |api, id| {
            let mission = api.act(id, &action)?;
            if let Some(approved) = approved {
                approved.start(own);
            }
            Ok(mission)
        });
    }

    /// Approves reading a page, and lets all agents read its site from now on.
    pub fn trust(&mut self, site: String, request: usize, cx: &mut Context<Self>) {
        let done = Notice::Trusted(site.clone());
        self.perform(Some(done), cx, move |api, id| {
            trust(api, id, &site, request)
        });
    }

    /// Does something to the conversation, unless it is already busy with
    /// something else, then emits `done`.
    fn perform(
        &mut self,
        done: Option<Notice>,
        cx: &mut Context<Self>,
        change: impl FnOnce(&dyn Api, Uuid) -> Result<Mission, Error> + Send + 'static,
    ) {
        let Place::Private { conversation, .. } = self.place else {
            return;
        };
        if self.is_acting {
            return;
        }
        self.is_acting = true;
        cx.notify();

        let result = ask(&self.api, cx, move |api| change(api, conversation));
        cx.spawn(async move |this, cx| {
            let result = result.await;
            // Fails if the channel was closed.
            let _ = this.update(cx, |this, cx| {
                this.is_acting = false;
                match result {
                    Ok(mission) => {
                        // Not to offer the same buttons again meanwhile.
                        if let Some(Content::Private { mission: known, .. }) = &mut this.content {
                            **known = mission;
                        }
                        if let Some(done) = done {
                            cx.emit(done);
                        }
                    }
                    Err(error) => cx.emit(Notice::Failed(error)),
                }
                this.refresh();
                cx.notify();
            });
        })
        .detach();
    }

    pub fn load_older(&mut self, cx: &mut Context<Self>) {
        let (Place::Private { conversation, .. }, Some(end), true) =
            (self.place, self.first_position(), self.has_older())
        else {
            return;
        };
        self.is_loading_older = true;
        cx.notify();

        let older = ask(&self.api, cx, move |api| {
            read(api, conversation, end.saturating_sub(JOURNAL_LEN), end)
        });
        cx.spawn(async move |this, cx| {
            let older = older.await;
            // Fails if the channel was closed.
            let _ = this.update(cx, |this, cx| {
                this.is_loading_older = false;
                match (older, &mut this.content) {
                    (Ok(older), Some(Content::Private { entries, .. })) => {
                        entries.splice(0..0, older);
                        this.update_lines();
                    }
                    (Err(error), _) => this.error = Some(error),
                    (Ok(_), _) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn first_position(&self) -> Option<usize> {
        match self.content.as_ref()? {
            Content::General(_) => None,
            Content::Private { entries, .. } => Some(entries.first()?.position),
        }
    }

    /// Asks everything again, soon.
    fn refresh(&self) {
        // Fails if this is already planned.
        let _ = self.wake.try_send(());
    }

    fn fetch(&self, cx: &Context<Self>) -> Task<Result<Content, Error>> {
        // Journals only grow.
        let known = match &self.content {
            Some(Content::Private { entries, .. }) => entries.last().map(|last| last.position + 1),
            _ => None,
        };
        let place = self.place;
        ask(&self.api, cx, move |api| match place {
            Place::General => Ok(Content::General(api.general()?)),
            Place::Private { conversation, .. } => {
                let mission = Box::new(api.mission(conversation)?);
                let end = mission.journal_len;
                let start = known.unwrap_or(end.saturating_sub(JOURNAL_LEN));
                let entries = read(api, conversation, start, end)?;
                Ok(Content::Private { mission, entries })
            }
        })
    }

    fn apply(&mut self, content: Result<Content, Error>, cx: &mut Context<Self>) {
        match content {
            Ok(mut content) => {
                if let (
                    Some(Content::Private { entries: known, .. }),
                    Content::Private { entries, .. },
                ) = (&mut self.content, &mut content)
                {
                    known.append(entries);
                    *entries = mem::take(known);
                }
                self.content = Some(content);
                self.error = None;
                self.update_lines();
            }
            // What is already known stays visible.
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    fn update_lines(&mut self) {
        let mut lines: Vec<_> = match (&self.content, self.place) {
            (Some(Content::General(messages)), _) => messages
                .iter()
                .map(|message| Line::Message {
                    author: message.author,
                    at: Some(message.at),
                    text: message.text.clone(),
                })
                .collect(),
            (Some(Content::Private { entries, .. }), Place::Private { colleague, .. }) => {
                private_lines(entries, colleague)
            }
            _ => Vec::new(),
        };

        // Colleagues that are busy delay the end of sending, not the message.
        let is_seen = |message: &Outgoing| {
            lines.iter().rev().any(|line| {
                matches!(line, Line::Message { author: None, at, text }
                    if *text == message.text && message.since.is_some() && *at >= message.since)
            })
        };
        self.outbox
            .retain(|message| !(message.is_sent && is_seen(message)));
        let sending: Vec<_> = self
            .outbox
            .iter()
            .filter(|message| !is_seen(message))
            .map(|message| Line::Message {
                author: None,
                at: None,
                text: message.text.clone(),
            })
            .collect();
        lines.extend(sending);
        self.lines = lines;
    }
}

/// What the last message of the human in a conversation still waits for.
#[derive(Debug, Default, PartialEq)]
struct Pending {
    is_unanswered: bool,
    /// The missions that were asked about it, and said nothing since.
    asked: Vec<Uuid>,
}

fn pending(entries: &[Entry]) -> Pending {
    let mut pending = Pending::default();
    for entry in entries {
        match &entry.event {
            Event::HumanSaid {
                channel: Channel::Private,
                ..
            } => {
                pending = Pending {
                    is_unanswered: true,
                    asked: Vec::new(),
                };
            }
            // Resting without a word is an answer too.
            Event::AgentSaid {
                channel: Channel::Private,
                ..
            }
            | Event::Idled
            | Event::Slept { .. }
            // Its steps say enough.
            | Event::SprintChanged { .. } => pending.is_unanswered = false,
            Event::SkillSucceeded { skill, input, .. } if skill == "run_mission" => {
                let id = input.lines().next().unwrap_or_default();
                pending.asked.extend(id.trim().parse::<Uuid>());
            }
            Event::MissionReported { mission, .. } => pending.asked.retain(|id| id != mission),
            _ => {}
        }
    }
    pending
}

/// Those who should reply to the last message of the human in the general channel. They
/// may also stay silent: nothing is expected from them after a while.
fn expected(messages: &[GeneralMessage], colleagues: &[(Uuid, &str)], now: Timestamp) -> Vec<Uuid> {
    let Some(last) = messages
        .iter()
        .rposition(|message| message.author.is_none())
    else {
        return Vec::new();
    };
    let (message, replies) = (&messages[last], &messages[last + 1..]);
    if now.duration_since(message.at) > MAX_WAIT {
        return Vec::new();
    }
    let is_named = |(_, name): &&(Uuid, &str)| protocol::mentions(&message.text, name);
    let is_for_all = !colleagues.iter().any(|colleague| is_named(&colleague));
    colleagues
        .iter()
        .filter(|colleague| is_for_all || is_named(colleague))
        .map(|(id, _)| *id)
        .filter(|id| replies.iter().all(|reply| reply.author != Some(*id)))
        .collect()
}

/// Entries of a journal from `start` to `end`, excluded.
fn read(api: &dyn Api, id: Uuid, start: usize, end: usize) -> Result<Vec<Entry>, Error> {
    let mut entries = Vec::new();
    let mut next = Some(start);
    while let Some(from) = next.filter(|from| *from < end) {
        let page = api.journal(id, from)?;
        entries.extend(page.entries);
        next = page.next;
    }
    entries.retain(|entry| entry.position < end);
    Ok(entries)
}

/// What the private channel shows.
fn private_lines(entries: &[Entry], colleague: Uuid) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let mut is_sprinting = false;
    for entry in entries {
        match &entry.event {
            Event::SprintChanged { sprint } => is_sprinting = sprint.current().is_some(),
            // Its steps say enough.
            Event::SkillSucceeded { .. } | Event::SkillFailed { .. } if is_sprinting => continue,
            _ => {}
        }
        let Some(new) = line(entry, colleague) else {
            continue;
        };
        // A sprint is a single line, that changes.
        if let Line::Sprint {
            mission, sprint, ..
        } = &new
        {
            let id = |mission: &Option<(Uuid, String)>| mission.as_ref().map(|(id, _)| *id);
            let known = lines.iter_mut().rev().find_map(|line| match line {
                Line::Sprint {
                    mission: other,
                    sprint: known,
                    ..
                } if id(other) == id(mission) && known.number == sprint.number => Some(known),
                _ => None,
            });
            if let Some(known) = known {
                known.clone_from(sprint);
                continue;
            }
        }
        if let Some(Line::Activity(known)) = lines.last_mut()
            && known.last().is_some_and(|last| is_same(last, entry))
        {
            known.push(entry.clone());
            continue;
        }
        lines.push(new);
    }
    lines
}

/// Whether an agent did the same thing twice. Failures stay apart, each with its reason.
fn is_same(a: &Entry, b: &Entry) -> bool {
    match (&a.event, &b.event) {
        (Event::SkillSucceeded { skill, .. }, Event::SkillSucceeded { skill: other, .. }) => {
            skill == other
        }
        _ => false,
    }
}

/// What the private channel shows of an entry. The journal has the rest.
fn line(entry: &Entry, colleague: Uuid) -> Option<Line> {
    let message = |author, text: &str| Line::Message {
        author,
        at: Some(entry.at),
        text: text.to_owned(),
    };
    match &entry.event {
        Event::HumanSaid {
            channel: Channel::Private,
            text,
        } => Some(message(None, text)),
        Event::AgentSaid {
            channel: Channel::Private,
            text,
        } => Some(message(Some(colleague), text)),
        Event::SprintChanged { sprint } => Some(Line::Sprint {
            author: colleague,
            at: entry.at,
            mission: None,
            sprint: sprint.clone(),
        }),
        Event::MissionReported {
            mission,
            objective,
            report: Report::Sprint { sprint },
        } => Some(Line::Sprint {
            author: colleague,
            at: entry.at,
            mission: Some((*mission, objective.clone())),
            sprint: sprint.clone(),
        }),
        Event::MissionReported {
            mission,
            objective,
            report,
        } => Some(Line::Report {
            author: colleague,
            at: entry.at,
            mission: *mission,
            objective: objective.clone(),
            report: report.clone(),
        }),
        Event::HumanSaid { .. }
        | Event::AgentSaid { .. }
        | Event::NoteSaved { .. }
        | Event::NoteDeleted { .. }
        | Event::NoteRejected { .. }
        | Event::Slept { .. }
        | Event::Idled
        | Event::PromiseChanged { .. }
        | Event::RoundStarted
        | Event::Followed { .. }
        | Event::ProjectOpened { .. }
        | Event::ProjectNoted { .. }
        | Event::ReviewStarted { .. }
        | Event::ReviewerRead { .. }
        | Event::Reviewed { .. }
        | Event::ReviewStopped { .. }
        | Event::Signaled { .. } => None,
        Event::SkillSucceeded { .. }
        | Event::SkillFailed { .. }
        | Event::ApprovalRequested { .. }
        | Event::ApprovalGranted { .. }
        | Event::ApprovalDenied { .. }
        | Event::Requested { .. }
        | Event::HumanAsked { .. }
        | Event::HumanAnswered { .. }
        | Event::BrainFailed { .. }
        | Event::StepLimitReached
        | Event::OutOfBudget { .. }
        | Event::Assigned { .. }
        | Event::Unassigned
        | Event::Redefined { .. }
        | Event::Completed { .. } => Some(Line::Activity(vec![entry.clone()])),
    }
}

/// Whether the agent can't go on without the human.
pub fn is_waiting(mission: &Mission) -> bool {
    matches!(
        mission.state,
        State::AwaitingApproval { .. } | State::AwaitingAnswer { .. }
    )
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use client::{Demo, Http};
    use gpui::{AppContext, TestAppContext};

    use super::*;

    fn open(
        api: Arc<dyn Api>,
        place: Place,
        cx: &mut TestAppContext,
    ) -> (Entity<Thread>, Entity<Live>) {
        let live = cx.new(|_| Live::silent());
        let thread = cx.new(|cx| Thread::new(api, &live, place, cx));
        cx.run_until_parked();
        (thread, live)
    }

    fn private(demo: &Demo, index: usize) -> Place {
        let colleague = demo.colleagues().unwrap().swap_remove(index);
        Place::Private {
            colleague: colleague.id,
            conversation: colleague.conversation.id,
        }
    }

    fn texts(thread: &Entity<Thread>, cx: &TestAppContext) -> Vec<String> {
        thread.read_with(cx, |thread, _| {
            let lines = thread.lines().iter();
            lines
                .map(|line| match line {
                    Line::Message { author, at, text } => {
                        let author = if author.is_some() { "agent" } else { "me" };
                        let sending = if at.is_none() { "…" } else { "" };
                        format!("{author}: {text}{sending}")
                    }
                    Line::Activity(_) => "activity".into(),
                    Line::Report { .. } => "report".into(),
                    Line::Sprint { sprint, .. } => {
                        format!("sprint {}/{}", sprint.done(), sprint.steps.len())
                    }
                })
                .collect()
        })
    }

    fn notices(thread: &Entity<Thread>, cx: &mut TestAppContext) -> Rc<RefCell<Vec<Notice>>> {
        let notices = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&notices);
        cx.update(|cx| {
            cx.subscribe(thread, move |_, notice: &Notice, _| {
                log.borrow_mut().push(notice.clone());
            })
            .detach();
        });
        notices
    }

    #[gpui::test]
    fn message_is_shown_while_it_is_sent(cx: &mut TestAppContext) {
        let demo = Arc::new(Demo::empty());
        demo.create_colleague("Ada", "", None).unwrap();
        for place in [Place::General, private(&demo, 0)] {
            let (thread, _) = open(demo.clone(), place, cx);
            thread.update(cx, |thread, cx| {
                thread.say("Un".into(), cx);
                thread.say("Deux".into(), cx);
            });
            assert_eq!(texts(&thread, cx), ["me: Un…", "me: Deux…"]);
            cx.run_until_parked();
            let reply = "agent: Bien reçu, je m'en occupe.";
            assert_eq!(texts(&thread, cx), ["me: Un", reply, "me: Deux", reply]);
        }
    }

    #[gpui::test]
    fn message_that_fails_is_given_back(cx: &mut TestAppContext) {
        let nobody = Http::new("127.0.0.1:1", "token").unwrap();
        let (thread, _) = open(Arc::new(nobody), Place::General, cx);
        let unsent = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&unsent);
        let notices = notices(&thread, cx);
        cx.update(|cx| {
            cx.subscribe(&thread, move |_, Unsent(text), _| {
                log.borrow_mut().push(text.clone());
            })
            .detach();
        });
        thread.update(cx, |thread, cx| {
            thread.say("Un".into(), cx);
            thread.say("Deux".into(), cx);
        });
        cx.run_until_parked();
        assert_eq!(*unsent.borrow(), ["Un\nDeux"]);
        assert!(texts(&thread, cx).is_empty());
        assert!(matches!(notices.borrow()[..], [Notice::Failed(_)]));
    }

    #[gpui::test]
    fn message_without_recipient_is_reported(cx: &mut TestAppContext) {
        let (thread, _) = open(Arc::new(Demo::empty()), Place::General, cx);
        let notices = notices(&thread, cx);
        thread.update(cx, |thread, cx| thread.say("Hé ho".into(), cx));
        cx.run_until_parked();
        assert_eq!(*notices.borrow(), [Notice::Unheard]);
    }

    #[gpui::test]
    fn request_is_approved_once(cx: &mut TestAppContext) {
        let demo = Arc::new(Demo::new());
        let (thread, _) = open(demo.clone(), private(&demo, 0), cx);
        let request = thread.read_with(cx, |thread, _| match thread.mission().unwrap().state {
            State::AwaitingApproval { request, .. } => request,
            _ => panic!("Ada should wait"),
        });
        let notices = notices(&thread, cx);
        thread.update(cx, |thread, cx| {
            thread.act(Action::Approve { request }, cx);
            // Such as a double click.
            thread.act(Action::Approve { request }, cx);
        });
        cx.run_until_parked();
        thread.read_with(cx, |thread, _| {
            assert!(notices.borrow().is_empty() && !thread.is_acting());
            assert_eq!(thread.mission().unwrap().state, State::Idle);
        });
    }

    #[test]
    fn a_reply_is_expected_until_it_comes() {
        let id = Uuid::from_u128(7);
        let entries = |events: Vec<Event>| -> Vec<_> {
            let entry = |(position, event)| Entry {
                position,
                at: Timestamp::UNIX_EPOCH,
                event,
            };
            events.into_iter().enumerate().map(entry).collect()
        };
        let heard = |channel| Event::HumanSaid {
            text: "?".into(),
            channel,
        };
        let said = || Event::AgentSaid {
            text: "!".into(),
            channel: Channel::Private,
        };
        let ran = || Event::SkillSucceeded {
            skill: "run_mission".into(),
            input: format!("{id}\nAny mail?"),
            output: String::new(),
        };
        let reported = || Event::MissionReported {
            mission: id,
            objective: String::new(),
            report: Report::Said { text: "!".into() },
        };
        let check = |events, is_unanswered, asked: &[Uuid]| {
            let asked = asked.to_vec();
            let expected = Pending {
                is_unanswered,
                asked,
            };
            assert_eq!(pending(&entries(events)), expected);
        };
        check(vec![], false, &[]);
        check(vec![heard(Channel::General)], false, &[]);
        check(vec![said(), heard(Channel::Private)], true, &[]);
        check(vec![heard(Channel::Private), said()], false, &[]);
        check(vec![heard(Channel::Private), Event::Idled], false, &[]);
        let run = || vec![heard(Channel::Private), ran(), said()];
        check(run(), false, &[id]);
        check([run(), vec![reported()]].concat(), false, &[]);
    }

    #[test]
    fn a_sprint_is_one_line_that_changes() {
        use protocol::{Step, StepStatus as S};
        let sprint = |number, statuses: &[S]| {
            let steps = statuses.iter().map(|status| Step {
                title: "Read".into(),
                status: *status,
            });
            Sprint {
                number,
                steps: steps.collect(),
            }
        };
        let own = |sprint| Event::SprintChanged { sprint };
        let reported = |id, sprint| Event::MissionReported {
            mission: Uuid::from_u128(id),
            objective: "Test".into(),
            report: Report::Sprint { sprint },
        };
        let ran = || Event::SkillSucceeded {
            skill: "read_file".into(),
            input: String::new(),
            output: String::new(),
        };
        let events = [
            ran(),
            own(sprint(1, &[S::Active, S::Pending])),
            reported(7, sprint(1, &[S::Active])),
            ran(),
            reported(8, sprint(1, &[S::Active])),
            own(sprint(1, &[S::Done, S::Active])),
            reported(7, sprint(1, &[S::Done])),
            own(sprint(1, &[S::Done, S::Done])),
            ran(),
            reported(7, sprint(9, &[S::Active])),
        ];
        let entries: Vec<_> = events
            .into_iter()
            .enumerate()
            .map(|(position, event)| Entry {
                position,
                at: Timestamp::UNIX_EPOCH,
                event,
            })
            .collect();
        let lines = private_lines(&entries, Uuid::nil());
        let shown: Vec<_> = lines
            .iter()
            .map(|line| match line {
                Line::Sprint { sprint, .. } => format!("{}/{}", sprint.done(), sprint.steps.len()),
                _ => "-".into(),
            })
            .collect();
        // What it does meanwhile is hidden, but not before nor after.
        assert_eq!(shown, ["-", "2/2", "1/1", "0/1", "-", "0/1"]);
    }

    #[test]
    fn same_actions_in_a_row_are_a_single_line() {
        let used = |skill: &str, input: &str| Event::SkillSucceeded {
            skill: skill.into(),
            input: input.into(),
            output: String::new(),
        };
        let failed = || Event::SkillFailed {
            skill: "read_web_page".into(),
            input: "3500".into(),
            error: "invalid".into(),
        };
        let said = Event::AgentSaid {
            text: "Hi".into(),
            channel: Channel::Private,
        };
        let page = |start: &str| used("read_web_page", &format!("https://a.fr\n{start}"));
        let events = [
            page(""),
            page("3500"),
            Event::Idled,
            page("7000"),
            failed(),
            failed(),
            page(""),
            used("read_file", "a.txt"),
            page(""),
            said,
            page(""),
        ];
        let entry = |(position, event)| Entry {
            position,
            at: Timestamp::UNIX_EPOCH,
            event,
        };
        let entries: Vec<_> = events.into_iter().enumerate().map(entry).collect();
        let counts = |entries: &[Entry]| {
            let lines = private_lines(entries, Uuid::nil()).into_iter();
            let counts = lines.map(|line| match line {
                Line::Activity(entries) => entries.len(),
                _ => 0,
            });
            counts.collect::<Vec<_>>()
        };
        assert_eq!(counts(&entries), [3, 1, 1, 1, 1, 1, 0, 1]);
        // The older ones come later.
        assert_eq!(counts(&entries[1..]), [2, 1, 1, 1, 1, 1, 0, 1]);
        assert_eq!(
            crate::labels::targets(&entries[..4]),
            "https://a.fr\nhttps://a.fr · 3500\nhttps://a.fr · 7000"
        );
    }

    #[test]
    fn those_who_got_a_message_are_expected_to_reply() {
        let [ada, bob] = [1, 2].map(Uuid::from_u128);
        let names = [(ada, "Ada"), (bob, "Bob")];
        let message = |author, text: &str| GeneralMessage {
            at: Timestamp::UNIX_EPOCH,
            author,
            text: text.into(),
        };
        let now = Timestamp::UNIX_EPOCH;
        let hi = message(None, "Hi");
        assert!(expected(&[], &names, now).is_empty());
        assert_eq!(expected(std::slice::from_ref(&hi), &names, now), [ada, bob]);
        let replied = [hi, message(Some(ada), "Hi")];
        assert_eq!(expected(&replied, &names, now), [bob]);
        let named = [message(None, "@ada?")];
        assert_eq!(expected(&named, &names, now), [ada]);
        let later = now + SignedDuration::from_hours(1);
        assert!(expected(&named, &names, later).is_empty());
    }

    #[gpui::test]
    fn long_conversation_is_read_by_parts(cx: &mut TestAppContext) {
        let demo = Arc::new(Demo::empty());
        demo.create_colleague("Ada", "", None).unwrap();
        let place @ Place::Private { conversation, .. } = private(&demo, 0) else {
            unreachable!()
        };
        // Each one adds 3 entries, 2 of which are messages.
        let say = |text: String| demo.act(conversation, &Action::Say { text }).unwrap();
        for index in 0..100 {
            say(index.to_string());
        }
        let (thread, live) = open(demo.clone(), place, cx);
        assert!(texts(&thread, cx).len() < 140);

        say("Nouveau".into());
        live.update(cx, |_, cx| cx.emit(Update::Mission { id: conversation }));
        thread.update(cx, |thread, cx| thread.load_older(cx));
        cx.run_until_parked();
        let texts = texts(&thread, cx);
        assert_eq!(texts.len(), 202);
        assert_eq!(texts[0], "me: 0");
        assert_eq!(texts[200], "me: Nouveau");
        thread.read_with(cx, |thread, _| assert!(!thread.has_older()));
    }
}
