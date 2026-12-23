use uuid::Uuid;

/// The screens of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Missions,
    Mission(Uuid),
}

/// Emitted by a screen to show another one.
pub struct Navigate(pub Route);
