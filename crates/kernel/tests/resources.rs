use crate::common;
use kernel::World;
use protocol::FeatureFlags;
use serde_json::json;

fn topology() -> kernel::Topology {
    common::two_places(json!([
        {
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
        },
        {
            "id": "axe", "name": "斧头", "locale": "loc_a", "portable": true,
            "tool": {"kind": "axe", "durability": 2}, "verbs": []
        }
    ]))
}

fn world() -> World {
    let mut w = common::world_with(topology(), 420.0, &[("r", "阿树", "loc_a")]);
    w.set_features(FeatureFlags {
        resources: true,
        skills: true,
        ..Default::default()
    });
    w
}

fn draft(tool: Option<&str>) -> serde_json::Value {
    let mut gather = json!({"action_id": "chop"});
    if let Some(tool) = tool {
        gather["tool_id"] = json!(tool);
    }
    json!({"intent": {"verb": "采集"}, "prop_id": "node", "gather": gather})
}

fn logs(w: &World) -> u32 {
    w.topo
        .props()
        .iter()
        .filter(|p| {
            p.definition
                .as_deref()
                .is_some_and(|d| d.starts_with("test:log"))
        })
        .filter(|p| w.inventory().carried_by(&p.id, "r"))
        .count() as u32
}

#[test]
fn gather_uses_supply_skill_and_tool_durability() {
    let mut w = world();
    common::run(&mut w, "r", "g1", draft(Some("axe"))).unwrap();
    let result = common::finish(&mut w, "r", "g1");
    assert_eq!(
        result.status,
        protocol::ActionStatus::Succeeded,
        "{:?}",
        result.reason
    );
    assert_eq!(logs(&w), 2);
    assert_eq!(
        w.actor("r").unwrap().skills[&protocol::GatherSkill::Woodcutting].xp,
        1
    );
    assert_eq!(w.props().tool_durability("axe", 2), 1);
    assert_eq!(
        w.topo
            .props()
            .iter()
            .find(|p| p.id == "node")
            .and_then(|p| p.verbs[0].action.as_ref())
            .and_then(|a| w.props().supply_remaining("node", a)),
        Some(1)
    );
}

#[test]
fn gather_without_tool_is_slower_and_yields_less() {
    let mut w = world();
    common::run(&mut w, "r", "g2", draft(None)).unwrap();
    let result = common::finish(&mut w, "r", "g2");
    assert_eq!(
        result.status,
        protocol::ActionStatus::Succeeded,
        "{:?}",
        result.reason
    );
    assert_eq!(logs(&w), 1);
}

#[test]
fn gather_works_without_skill_tracking_when_skills_flag_is_off() {
    let mut w = common::world_with(topology(), 420.0, &[("r", "阿树", "loc_a")]);
    w.set_features(FeatureFlags {
        resources: true,
        ..Default::default()
    });
    common::run(&mut w, "r", "g5", draft(None)).unwrap();
    common::finish(&mut w, "r", "g5");
    assert!(w.actor("r").unwrap().skills.is_empty());
}

#[test]
fn gather_is_rejected_when_flag_is_off() {
    let mut w = common::world_with(topology(), 420.0, &[("r", "阿树", "loc_a")]);
    let err = common::run(&mut w, "r", "g3", draft(Some("axe"))).unwrap_err();
    assert!(err.to_string().contains("开关未开启"), "{err}");
}

#[test]
fn gather_stops_when_node_supply_is_exhausted() {
    let mut w = world();
    for group in ["a", "b"] {
        common::run(&mut w, "r", group, draft(None)).unwrap();
        common::finish(&mut w, "r", group);
    }
    let err = common::run(&mut w, "r", "c", draft(None)).unwrap_err();
    assert!(err.to_string().contains("已耗尽"), "{err}");
}

#[test]
fn skills_and_tool_durability_survive_reload() {
    let mut w = world();
    common::run(&mut w, "r", "g4", draft(Some("axe"))).unwrap();
    common::finish(&mut w, "r", "g4");
    let mut fresh = common::world_with(topology(), 420.0, &[("r", "阿树", "loc_a")]);
    fresh.set_features(FeatureFlags {
        resources: true,
        skills: true,
        ..Default::default()
    });
    let restored = common::restore(&w, fresh);
    assert_eq!(
        restored.actor("r").unwrap().skills[&protocol::GatherSkill::Woodcutting].xp,
        1
    );
    assert_eq!(restored.props().tool_durability("axe", 2), 1);
}
