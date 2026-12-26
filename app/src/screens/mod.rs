//! One file per screen. A screen shows the state with components, and turns
//! clicks into actions on the state.

mod administration;
mod channel;
mod mission;
mod missions;
mod requests;
mod workspace;

pub use administration::AdministrationScreen;
pub use channel::ChannelScreen;
pub use mission::MissionScreen;
pub use missions::MissionsScreen;
pub use requests::RequestsScreen;
pub use workspace::WorkspaceScreen;
