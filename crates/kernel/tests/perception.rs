use crate::common;
use kernel::state::{CharacterState, StateKind};

#[test]
fn hidden_people_are_not_seen_but_still_make_a_nearby_sound() {
    let mut w = common::world_with(
        common::two_places(serde_json::json!([])),
        420.0,
        &[("r1", "阿树", "loc_a"), ("r2", "小禾", "loc_a")],
    );
    assert!(w.can_perceive_actor("r1", "r2"));
    w.apply_state(
        "r2",
        CharacterState::new(StateKind::Hidden, "躲藏", 420.0, Some(30.0), None),
    )
    .unwrap();
    assert!(!w.can_perceive_actor("r1", "r2"));
    assert!(w.can_hear_actor("r1", "r2"));
    assert!(!w.can_hear_actor("r1", "r1"));
}
