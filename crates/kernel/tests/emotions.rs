use crate::common;
use kernel::World;
use protocol::FeatureFlags;
use serde_json::json;

fn world() -> World {
    let mut w = common::world_with(
        common::two_places(json!([])),
        420.0,
        &[("a", "阿树", "loc_a")],
    );
    w.set_features(FeatureFlags {
        emotions: true,
        ..Default::default()
    });
    w
}

#[test]
fn emotions_clamp_and_are_hidden_without_flag() {
    let mut w = world();
    w.adjust_emotions("a", 200.0, 200.0, -10.0);
    let view = w.emotion_view("a").unwrap();
    assert_eq!(view.valence, 100.0);
    assert_eq!(view.stress, 100.0);
    assert_eq!(view.grief, 0.0);
    assert_eq!(view.reason.as_deref(), Some("日常变化"));
    assert_eq!(view.delta.unwrap().valence, 200.0);

    let mut off = common::world_with(
        common::two_places(json!([])),
        420.0,
        &[("a", "阿树", "loc_a")],
    );
    off.adjust_emotions("a", 10.0, 10.0, 10.0);
    assert!(off.emotion_view("a").is_none());
}

#[test]
fn emotions_survive_reload() {
    let mut w = world();
    w.adjust_emotions("a", 12.0, 8.0, 3.0);
    let mut fresh = world();
    fresh.set_features(FeatureFlags {
        emotions: true,
        ..Default::default()
    });
    let restored = common::restore(&w, fresh);
    let view = restored.emotion_view("a").unwrap();
    assert_eq!(view.valence, 12.0);
    assert_eq!(view.stress, 8.0);
    assert_eq!(view.grief, 3.0);
}
