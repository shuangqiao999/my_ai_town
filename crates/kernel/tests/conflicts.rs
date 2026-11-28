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
        conflicts: true,
        ..Default::default()
    });
    w
}

#[test]
fn grievances_accumulate_and_are_hidden_without_flag() {
    let mut w = world();
    w.add_grievance("a", "b", 30.0, "被推倒");
    w.add_grievance("a", "b", 20.0, "被抢");
    let view = &w.conflict_views("a")[0];
    assert_eq!(view.name, "小禾");
    assert_eq!(view.severity, 50.0);
    assert_eq!(view.cause, "被抢");

    let mut off = common::world_with(
        common::two_places(json!([])),
        420.0,
        &[("a", "阿树", "loc_a")],
    );
    off.add_grievance("a", "b", 10.0, "无");
    assert!(off.conflict_views("a").is_empty());
}

#[test]
fn grievances_survive_reload() {
    let mut w = world();
    w.add_grievance("a", "b", 30.0, "被偷");
    let mut fresh = world();
    fresh.set_features(FeatureFlags {
        conflicts: true,
        ..Default::default()
    });
    let restored = common::restore(&w, fresh);
    assert_eq!(restored.conflict_views("a")[0].severity, 30.0);
}
