use crate::support;
use agent::session::{PendingTool, Session};
use kernel::{Topology, World};
use protocol::FeatureFlags;
use serde_json::{json, Value};

fn has_gather(w: &kernel::World) -> bool {
    agent::tools::life_definitions(w, "r1")
        .iter()
        .any(|tool| tool["function"]["name"] == "gather")
}

fn node_world() -> World {
    let mut data: Value = serde_json::from_str(include_str!("fixtures/two_places.json")).unwrap();
    data["props"] = json!([{
        "id": "node", "name": "倒木", "locale": "loc_a",
        "verbs": [{
            "verb": "砍柴", "duration_minutes": 10,
            "action": {
                "id": "chop", "label": "砍柴", "duration_minutes": 10,
                "during": [{"kind": "labor"}], "completion": "activity",
                "supply": {"initial": 2, "cost": 1, "restock": {"amount": 1, "max": 2}},
                "resource": {
                    "resource": "wood", "skill": "woodcutting",
                    "base_yield": 1, "tool": "axe",
                    "tool_bonus_percent": 50, "tool_durability_cost": 1
                },
                "on_complete": [{
                    "kind": "give_item", "count": 1,
                    "item": {"id": "test:log", "version": 1, "name": "木料", "portable": true, "stack_limit": 5, "actions": []}
                }]
            }
        }]
    }]);
    let mut w = World::new(
        Topology::from_json(&data.to_string(), &support::catalog()).unwrap(),
        420.0,
        support::need_rules(),
    );
    w.spawn("r1", "阿树", "loc_a").unwrap();
    w.enable_agent("r1").unwrap();
    w
}

#[test]
fn gather_tool_and_resource_nodes_appear_only_when_resources_flag_is_on() {
    let mut w = node_world();
    assert!(!has_gather(&w));
    let (observed, _) = agent::observation::observe(&w, "r1", 0).unwrap();
    assert!(observed.get("resource_nodes").is_none());

    w.set_features(FeatureFlags {
        resources: true,
        skills: true,
        ..Default::default()
    });
    assert!(has_gather(&w));
    let (observed, _) = agent::observation::observe(&w, "r1", 0).unwrap();
    assert_eq!(observed["resource_nodes"][0]["id"], "node");
}

#[test]
fn gather_tool_submits_a_gather_action() {
    let mut w = node_world();
    w.set_features(FeatureFlags {
        resources: true,
        skills: true,
        ..Default::default()
    });
    let mut s = Session::new(1, "r1", "");
    let out = support::call(
        &mut w,
        &mut s,
        "gather",
        json!({"node_id": "node", "action_id": "chop"}),
    )
    .unwrap();
    let agent::tools::ToolOutcome::Pending(PendingTool::Actions { group_id, .. }) = out else {
        panic!("采集应返回动作组");
    };
    for _ in 0..200 {
        if w.action_group("r1", &group_id).unwrap().status != protocol::GroupStatus::Running {
            break;
        }
        w.step(1.0);
    }
    assert_eq!(
        w.actor("r1").unwrap().skills[&protocol::GatherSkill::Woodcutting].xp,
        1
    );
}
