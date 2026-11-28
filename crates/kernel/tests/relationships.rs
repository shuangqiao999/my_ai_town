use crate::common;
use kernel::World;
use protocol::FeatureFlags;
use serde_json::json;

fn world() -> World {
    let mut w = common::world_with(
        common::two_places(json!([])),
        420.0,
        &[("a", "阿树", "loc_a"), ("b", "小禾", "loc_a")],
    );
    w.set_features(FeatureFlags {
        relationships: true,
        ..Default::default()
    });
    w
}

#[test]
fn relationship_scores_clamp_and_show_in_views() {
    let mut w = world();
    w.adjust_relationship("a", "b", 30.0, 10.0, 2.0);
    w.adjust_relationship("a", "b", -200.0, 200.0, -10.0);
    let view = &w.relationship_views("a")[0];
    assert_eq!(view.name, "小禾");
    assert_eq!(view.affinity, -100.0);
    assert_eq!(view.trust, 100.0);
    assert_eq!(view.fear, 0.0);
    let delta = view.delta.unwrap();
    assert_eq!(delta.affinity, -200.0);
    assert_eq!(delta.trust, 200.0);
}

#[test]
fn relationships_are_hidden_and_unchanged_when_flag_is_off() {
    let mut w = common::world_with(
        common::two_places(json!([])),
        420.0,
        &[("a", "阿树", "loc_a"), ("b", "小禾", "loc_a")],
    );
    w.adjust_relationship("a", "b", 30.0, 10.0, 2.0);
    assert!(w.relationship_views("a").is_empty());
}

#[test]
fn relationships_survive_reload() {
    let mut w = world();
    w.adjust_relationship("a", "b", 30.0, 10.0, 2.0);
    let mut fresh = world();
    fresh.set_features(FeatureFlags {
        relationships: true,
        ..Default::default()
    });
    let restored = common::restore(&w, fresh);
    assert_eq!(restored.relationship_views("a")[0].affinity, 30.0);
}
