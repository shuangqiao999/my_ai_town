use crate::common;
use kernel::World;
use protocol::FeatureFlags;
use serde_json::json;

fn world() -> World {
    let mut w = common::world_with(
        common::two_places(json!([{
            "id": "basket", "name": "篮子", "locale": "loc_a", "portable": true, "verbs": []
        }])),
        420.0,
        &[("r1", "阿树", "loc_a"), ("r2", "小禾", "loc_a")],
    );
    w.set_features(FeatureFlags {
        ownership: true,
        lifecycle: true,
        ..Default::default()
    });
    w
}

#[test]
fn adults_have_life_view_when_lifecycle_is_on() {
    let w = world();
    let life = w.life_view("r1").unwrap();
    assert_eq!(life.stage, protocol::LifeStage::Adult);
    assert_eq!(life.age_days, 30.0 * 365.0);
}

#[test]
fn estate_moves_to_a_living_resident_when_owner_dies() {
    let mut w = world();
    common::run(
        &mut w,
        "r1",
        "claim",
        json!({"intent": {"verb": "认领"}, "prop_id": "basket"}),
    )
    .unwrap();
    common::finish(&mut w, "r1", "claim");
    assert_eq!(w.props().owner("basket"), Some("r1"));
    w.inherit_ownership("r1");
    assert_eq!(w.props().owner("basket"), Some("r2"));
}

#[test]
fn estate_is_not_touched_when_lifecycle_flag_is_off() {
    let mut w = world();
    w.set_features(FeatureFlags {
        ownership: true,
        ..Default::default()
    });
    common::run(
        &mut w,
        "r1",
        "claim",
        json!({"intent": {"verb": "认领"}, "prop_id": "basket"}),
    )
    .unwrap();
    common::finish(&mut w, "r1", "claim");
    w.inherit_ownership("r1");
    assert_eq!(w.props().owner("basket"), Some("r1"));
}
