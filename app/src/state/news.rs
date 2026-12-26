//! What the human may miss when the app is behind other windows.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use client::Api;
use gpui::{App, AppContext, Task};
use protocol::{BudgetAlert, Channel, Event, Mission};
use uuid::Uuid;

use super::{Missions, Place, ask, is_waiting};
use crate::labels;

/// How many of the last entries of a conversation may hold its last message.
const LAST_ENTRIES: usize = 30;

/// What was known at some point.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Seen {
    general: usize,
    /// Unread messages of each colleague.
    unread: HashMap<Uuid, usize>,
    /// The missions and conversations that wait for the human.
    waiting: HashSet<Uuid>,
    /// `None` while the budget of the month is far, then whether it is spent.
    budget: Option<bool>,
}

/// Something new, that the human should be told about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum News {
    /// Someone wrote there.
    Message(Place),
    /// This mission, or the conversation of a colleague, needs the human.
    Waiting(Uuid),
    /// The budget of the month is almost spent, or is spent.
    Budget,
}

impl Seen {
    /// `None` until everything is known.
    pub fn of(missions: &Missions) -> Option<Self> {
        let all = missions.sorted()?;
        let colleagues = missions.colleagues();
        let conversations = colleagues.iter().map(|colleague| &colleague.conversation);
        let waiting = all.into_iter().chain(conversations);
        Some(Self {
            budget: missions.budget_alert().map(BudgetAlert::is_reached),
            general: missions.general_unread(),
            unread: colleagues.iter().map(|it| (it.id, it.unread)).collect(),
            waiting: waiting
                .filter(|mission| is_waiting(mission))
                .map(|mission| mission.id)
                .collect(),
        })
    }

    /// What happened since `before`: at most one thing for each colleague.
    pub fn since(&self, before: &Self, missions: &Missions) -> Vec<News> {
        let mut news = Vec::new();
        if self.general > before.general {
            news.push(News::Message(Place::General));
        }
        if self.budget > before.budget {
            news.push(News::Budget);
        }
        let mut told = HashSet::new();
        for colleague in missions.colleagues() {
            let count = |seen: &Self| seen.unread.get(&colleague.id).copied().unwrap_or(0);
            if count(self) > count(before) {
                told.insert(colleague.id);
                news.push(News::Message(Place::Private {
                    colleague: colleague.id,
                    conversation: colleague.conversation.id,
                }));
            }
        }
        for id in self.waiting.difference(&before.waiting) {
            let colleague = find(missions, *id).and_then(|mission| mission.colleague_id);
            // Its message already tells it.
            if colleague.is_none_or(|colleague| told.insert(colleague)) {
                news.push(News::Waiting(*id));
            }
        }
        news
    }

    /// Whether there is nothing more to say about the budget.
    pub fn is_budget_clear(&self) -> bool {
        self.budget.is_none()
    }

    /// Whether nothing is left to look at for a colleague, or in a mission without any. `None`
    /// is the general channel.
    pub fn is_clear(&self, id: Option<Uuid>, missions: &Missions) -> bool {
        let Some(id) = id else {
            return self.general == 0;
        };
        let is_waiting = self.waiting.iter().any(|mission| {
            *mission == id
                || find(missions, *mission).is_some_and(|mission| mission.colleague_id == Some(id))
        });
        self.unread.get(&id).is_none_or(|count| *count == 0) && !is_waiting
    }
}

/// A mission, or the conversation of a colleague.
pub fn find(missions: &Missions, id: Uuid) -> Option<&Mission> {
    let mut conversations = missions.colleagues().iter().map(|it| &it.conversation);
    let conversation = conversations.find(|conversation| conversation.id == id);
    conversation.or_else(|| missions.mission(id))
}

/// The last message written by a colleague there, with its author.
pub fn last_message(
    api: &Arc<dyn Api>,
    place: Place,
    missions: &Missions,
    cx: &App,
) -> Task<Option<(Uuid, String)>> {
    let (colleague, conversation) = match place {
        Place::General => {
            let messages = ask(api, cx, |api| api.general());
            return cx.background_spawn(async move {
                let messages = messages.await.ok()?.into_iter().rev();
                messages
                    .filter_map(|message| Some((message.author?, message.text)))
                    .next()
            });
        }
        Place::Private {
            colleague,
            conversation,
        } => (colleague, conversation),
    };
    let length = find(missions, conversation).map_or(0, |mission| mission.journal_len);
    let start = length.saturating_sub(LAST_ENTRIES);
    let page = ask(api, cx, move |api| api.journal(conversation, start));
    cx.background_spawn(async move {
        let entries = page.await.ok()?.entries.into_iter().rev();
        let text = entries
            .map(|entry| entry.event)
            .find_map(|event| match event {
                Event::AgentSaid {
                    channel: Channel::Private,
                    text,
                } => Some(text),
                Event::MissionReported { report, .. } => Some(labels::report(&report)),
                _ => None,
            })?;
        Some((colleague, text))
    })
}
