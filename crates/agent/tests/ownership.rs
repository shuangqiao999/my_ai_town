use crate::support;
use kernel::{Topology, World};
use protocol::FeatureFlags;
use serde_json::json;

fn world() -> World {
    let mut data: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/two_places.json")).unwrap();
    data["props"] = json!([{
        "id": "basket", "name": "篮子", "locale": "loc_a", "portable": true, "verbs": []
    }]);
    let mut w = World::new(
        Topology::from_json(&data.to_string(), &support::catalog()).unwrap(),
        420.0,
        support::need_rules(),
    );
    w.spawn("r1", "阿树", "loc_a").unwrap();
    w.spawn("r2", "小禾", "loc_a").unwrap();
    w.enable_agent("r1").unwrap();
    w.enable_agent("r2").unwrap();
    w.set_features(FeatureFlags {
        ownership: true,
        ..Default::default()
    });
    w
}

#[test]
fn observation_shows_owner_and_claim_hint() {
    let mut w = world();
    let revision = w.actor("r1").unwrap().actions.revision;
    w.run_actions(
        "r1",
        "claim",
        revision,
        &[serde_json::from_value(json!({"intent":{"verb":"认领"},"prop_id":"basket"})).unwrap()],
    )
    .unwrap();
    for _ in 0..100 {
        if w.action_group("r1", "claim").unwrap().status != protocol::GroupStatus::Running {
            break;
        }
        w.step(0.5);
    }
    let (seen, _) = agent::observation::observe(&w, "r2", 0).unwrap();
    assert_eq!(seen["visible_props"][0]["owner"], "阿树");
    assert_eq!(seen["visible_props"][0]["owned_by_self"], false);
    let map = agent::observation::static_map(&w, "r2").unwrap();
    assert!(map["basic_actions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|action| action["verb"] == "认领"));
}
