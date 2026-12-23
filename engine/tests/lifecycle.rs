//! Drives a mission through the public API only.

use engine::{Colleague, Mission, MissionStatus};

#[test]
fn mission_goes_from_draft_to_completed() {
    let ada = Colleague::new("Ada").unwrap();
    let mut mission = Mission::new(ada.id(), "Sort the inbox").unwrap();
    assert_eq!(mission.colleague_id(), Some(ada.id()));

    mission.submit().unwrap();
    mission.activate().unwrap();
    mission.pause().unwrap();
    mission.resume().unwrap();
    mission.complete().unwrap();

    assert_eq!(mission.status(), MissionStatus::Completed);
    assert!(mission.cancel().is_err());
}
