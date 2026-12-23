//! One file per screen. A screen shows the state with components, and turns
//! clicks into actions on the state.

mod channel;
mod mission;
mod missions;

pub use channel::ChannelScreen;
pub use mission::MissionScreen;
pub use missions::MissionsScreen;
