use crate::common;
use kernel::World;
use protocol::FeatureFlags;
use serde_json::json;

fn world() -> World {
    let mut w = common::world_with(
        common::two_places(json!([])),
        420.0,
        &[("r", "阿树", "loc_a")],
    );
    w.set_features(FeatureFlags {
        skills: true,
        ..Default::default()
    });
    w
}

#[test]
fn craft_tool_creates_a_usable_tool() {
    let mut w = world();
    let changes = w.craft_tool("r", protocol::ToolKind::Axe).unwrap();
    assert!(changes.iter().any(|line| line.contains("手斧")));
    assert!(w.topo.props().iter().any(|p| {
        p.definition
            .as_deref()
            .is_some_and(|d| d.starts_with("crafted:axe"))
            && w.inventory().carried_by(&p.id, "r")
    }));
}

#[test]
fn repair_rejects_a_full_tool() {
    let mut w = world();
    w.craft_tool("r", protocol::ToolKind::Axe).unwrap();
    let id = w
        .topo
        .props()
        .iter()
        .find(|p| {
            p.definition
                .as_deref()
                .is_some_and(|d| d.starts_with("crafted:axe"))
        })
        .unwrap()
        .id
        .clone();
    let err = w.repair_tool("r", &id).unwrap_err();
    assert!(err.to_string().contains("不需要修理"), "{err}");
}

#[test]
fn craft_is_rejected_without_skill_flag() {
    let mut w = common::world_with(
        common::two_places(json!([])),
        420.0,
        &[("r", "阿树", "loc_a")],
    );
    assert!(w.craft_tool("r", protocol::ToolKind::Axe).is_err());
}
