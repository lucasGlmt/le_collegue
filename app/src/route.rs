use uuid::Uuid;

use crate::state::Place;

/// The screens of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Channel(Place),
    /// The journal and notes of a private channel.
    Conversation {
        id: Uuid,
        place: Place,
    },
    /// What waits for the human.
    Requests,
    Missions,
    Mission(Uuid),
    Workspace,
    Administration,
}

/// Emitted by a screen to show another one.
pub struct Navigate(pub Route);
