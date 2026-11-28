use crate::common;
use kernel::World;
use protocol::FeatureFlags;
use serde_json::json;

fn world() -> World {
    let topo = common::two_places(json!([{
        "id": "basket", "name": "篮子", "locale": "loc_a", "portable": true, "verbs": []
    }]));
    let mut w = common::world_with(
        topo,
        420.0,
        &[("r1", "阿树", "loc_a"), ("r2", "小禾", "loc_a")],
    );
    w.set_features(FeatureFlags {
        ownership: true,
        ..Default::default()
    });
    w
}

fn property(verb: &str, prop: &str, to: Option<&str>) -> serde_json::Value {
    let mut v = json!({"intent": {"verb": verb}, "prop_id": prop});
    if let Some(to) = to {
        v["recipient"] = json!(to);
    }
    v
}

#[test]
fn claim_blocks_others_and_transfer_moves_ownership() {
    let mut w = world();
    common::run(&mut w, "r1", "claim", property("认领", "basket", None)).unwrap();
    common::finish(&mut w, "r1", "claim");
    assert_eq!(w.props().owner("basket"), Some("r1"));
    let owned = &w.owned_props("r1")[0];
    assert_eq!(owned.name, "篮子");
    assert_eq!(owned.quantity, 1);
    assert_eq!(owned.source, protocol::OwnedPropSource::Claim);
    assert!(owned.tradable);

    let refused = common::run(
        &mut w,
        "r2",
        "pick",
        json!({"intent": {"verb": "拾取"}, "inventory": {"operation": "pick_up", "items": ["basket"]}}),
    )
    .unwrap_err();
    assert!(refused.to_string().contains("归别人所有"), "{refused}");

    common::run(&mut w, "r1", "give", property("转让", "basket", Some("r2"))).unwrap();
    common::finish(&mut w, "r1", "give");
    assert_eq!(w.props().owner("basket"), Some("r2"));
    common::run(
        &mut w,
        "r2",
        "pick",
        json!({"intent": {"verb": "拾取"}, "inventory": {"operation": "pick_up", "items": ["basket"]}}),
    )
    .unwrap();
    common::finish(&mut w, "r2", "pick");
    assert!(w.inventory().carried_by("basket", "r2"));
}

#[test]
fn ownership_actions_are_rejected_when_flag_is_off() {
    let mut w = common::world_with(
        common::two_places(json!([{
            "id": "basket", "name": "篮子", "locale": "loc_a", "portable": true, "verbs": []
        }])),
        420.0,
        &[("r1", "阿树", "loc_a")],
    );
    let err = common::run(&mut w, "r1", "claim", property("认领", "basket", None)).unwrap_err();
    assert!(err.to_string().contains("开关未开启"), "{err}");
}

#[test]
fn ownership_survives_reload() {
    let mut w = world();
    common::run(&mut w, "r1", "claim", property("认领", "basket", None)).unwrap();
    common::finish(&mut w, "r1", "claim");
    let mut fresh = world();
    fresh.set_features(FeatureFlags {
        ownership: true,
        ..Default::default()
    });
    let restored = common::restore(&w, fresh);
    assert_eq!(restored.props().owner("basket"), Some("r1"));
}
