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
        culture: true,
        ..Default::default()
    });
    w
}

#[test]
fn culture_accumulates_and_is_hidden_without_flag() {
    let mut w = world();
    w.record_culture_with_actors(
        "互助",
        3.0,
        Some("阿树把篮子递给小禾".into()),
        vec!["阿树".into(), "小禾".into()],
    );
    w.record_culture("互助", 2.0, None);
    let view = w.culture_view().unwrap();
    assert_eq!(view.norms[0].name, "互助");
    assert_eq!(view.norms[0].weight, 5.0);
    assert_eq!(view.stories[0].text, "阿树把篮子递给小禾");
    assert_eq!(view.stories[0].actors, ["阿树", "小禾"]);
    assert_eq!(view.stories[0].at, 420.0);

    let mut off = common::world_with(
        common::two_places(json!([])),
        420.0,
        &[("a", "阿树", "loc_a")],
    );
    off.record_culture("互助", 1.0, None);
    assert!(off.culture_view().is_none());
}

#[test]
fn culture_survives_reload() {
    let mut w = world();
    w.record_culture("劳动", 4.0, None);
    let mut fresh = world();
    fresh.set_features(FeatureFlags {
        culture: true,
        ..Default::default()
    });
    let restored = common::restore(&w, fresh);
    assert_eq!(restored.culture_view().unwrap().norms[0].weight, 4.0);
}
