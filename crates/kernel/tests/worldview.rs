//! 世界观「禁止」规则的内核执行：被禁维度的动作入队、开始都被拒，
//! 不只是模型动作列表里看不见；规则跟着存档走；玩家化身不受限。
use crate::common;
use kernel::{
    avatar::{Area, Spot, Surface, WalkMap},
    World,
};
use protocol::{ActionDraft, Appearance, WorldBehavior, WorldTendency};
use serde_json::json;

fn world() -> World {
    common::world_with(
        common::two_places(serde_json::json!([])),
        420.0,
        &[("r1", "阿树", "loc_a"), ("r2", "小禾", "loc_a")],
    )
}

fn spot(locale: &str, x: f64, y: f64) -> Spot {
    Spot {
        locale: locale.into(),
        space: locale.into(),
        position: [x, y],
    }
}

#[test]
fn forbidden_conflict_rejects_physical_and_verbal_actions() {
    let mut w = world();
    w.set_behavior(WorldBehavior {
        conflict: WorldTendency::Forbid,
        ..Default::default()
    });
    // 内建动词的推搡被拒。
    let err = common::run(
        &mut w,
        "r1",
        "g1",
        json!({"intent":{"verb":"推搡"},"recipient":"r2"}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("世界观禁止冲突对抗"), "{err}");
    // 语义动作的殴打也被拒。
    let err = common::run(
        &mut w,
        "r1",
        "g2",
        json!({"action_id":"strike","intent":{"verb":"殴打"},"params":{"target":"r2","intensity":"light"},"recipient":"r2"}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("世界观禁止冲突对抗"), "{err}");
    // 辱骂归冲突维度：冲突被禁时辱骂一起被禁（insult_allowed 含 conflict_allowed）。
    let err = common::run(
        &mut w,
        "r1",
        "g3",
        json!({"action_id":"insult","intent":{"verb":"辱骂"},"params":{"target":"r2","words":"你个笨蛋"},"recipient":"r2"}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("世界观禁止辱骂挑衅"), "{err}");
}

#[test]
fn forbidden_property_deception_romance_reject_their_actions() {
    let mut w = world();
    w.set_behavior(WorldBehavior {
        property: WorldTendency::Forbid,
        deception: WorldTendency::Forbid,
        romance: WorldTendency::Forbid,
        ..Default::default()
    });
    // 财产侵犯：内建的抢、偷和被禁的抢夺都执行不了。
    for (id, draft) in [
        ("g1", json!({"intent":{"verb":"抢"},"recipient":"r2"})),
        ("g2", json!({"intent":{"verb":"偷"},"recipient":"r2"})),
        (
            "g3",
            json!({"action_id":"snatch","intent":{"verb":"抢夺"},"params":{"target":"r2","item":"test:can"},"recipient":"r2"}),
        ),
    ] {
        let err = common::run(&mut w, "r1", id, draft).unwrap_err();
        assert!(err.to_string().contains("世界观禁止抢夺偷窃"), "{err}");
    }
    // 权谋手段被禁。
    let err = common::run(
        &mut w,
        "r1",
        "g4",
        json!({"action_id":"deceive","intent":{"verb":"迷惑"},"params":{"target":"r2","claim":"东西是我丢的","intent":"嫁祸"},"recipient":"r2"}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("世界观禁止欺骗权谋"), "{err}");
    // 亲密与修复行为被禁。
    let err = common::run(
        &mut w,
        "r1",
        "g5",
        json!({"action_id":"confess_love","intent":{"verb":"表白"},"params":{"target":"r2","words":"我喜欢你"},"recipient":"r2"}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("世界观禁止亲密和解"), "{err}");
}

#[test]
fn default_behavior_leaves_actions_alone() {
    let mut w = world();
    common::run(
        &mut w,
        "r1",
        "g1",
        json!({"intent":{"verb":"推搡"},"recipient":"r2"}),
    )
    .unwrap();
    common::finish(&mut w, "r1", "g1");
    assert_eq!(w.actor("r2").unwrap().needs.health.value, 95.0);
}

#[test]
fn a_rule_change_stops_queued_actions_at_start() {
    let mut w = world();
    common::run(
        &mut w,
        "r1",
        "g1",
        json!({"intent":{"verb":"推搡"},"recipient":"r2"}),
    )
    .unwrap();
    // 排队中途改了规则：开始那一刻被拒，动作没做成。
    w.set_behavior(WorldBehavior {
        conflict: WorldTendency::Forbid,
        ..Default::default()
    });
    let result = common::finish(&mut w, "r1", "g1");
    assert_eq!(w.actor("r2").unwrap().needs.health.value, 100.0, "没被推");
    let reason = result.reason.unwrap_or_default();
    assert!(reason.contains("世界观禁止冲突对抗"), "{reason}");
}

#[test]
fn behavior_follows_the_save() {
    let mut w = world();
    let behavior = WorldBehavior {
        romance: WorldTendency::Forbid,
        ..Default::default()
    };
    w.set_behavior(behavior);
    let mut restored = common::restore(&w, world());
    assert_eq!(restored.behavior(), behavior);
    // 读档后禁止规则照样生效。
    let err = common::run(
        &mut restored,
        "r1",
        "g1",
        json!({"action_id":"confess_love","intent":{"verb":"表白"},"params":{"target":"r2","words":"我喜欢你"},"recipient":"r2"}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("世界观禁止亲密和解"), "{err}");
}

#[test]
fn the_players_avatar_is_not_bound_by_worldview() {
    let mut topo = common::two_places(json!([]));
    topo.entry = Some(serde_json::from_value(json!({"locale":"loc_a","station":"st_a"})).unwrap());
    let mut w = common::world_with(
        topo,
        420.0,
        &[("r1", "阿树", "loc_a"), ("r2", "小禾", "loc_a")],
    );
    w.walk_map = Some(std::sync::Arc::new(WalkMap {
        version: 1,
        svg_units_per_metre: 12.,
        metres_per_minute: 12.,
        surfaces: ["loc_a", "loc_b"]
            .into_iter()
            .map(|id| Surface {
                locale: id.into(),
                space: id.into(),
                area: Area::Rect {
                    min: [0., 0.],
                    max: [20., 20.],
                },
            })
            .collect(),
        stations: [
            ("st_a".into(), spot("loc_a", 2., 2.)),
            ("st_b".into(), spot("loc_b", 2., 2.)),
        ]
        .into(),
        props: std::collections::BTreeMap::new(),
        obstacles: vec![],
        portals: vec![],
        ..Default::default()
    }));
    w.set_behavior(WorldBehavior {
        conflict: WorldTendency::Forbid,
        ..Default::default()
    });
    w.avatar_enter(
        "aya",
        Appearance {
            marker: "我".into(),
            color: "#387963".into(),
            profile: None,
            look: None,
        },
    )
    .unwrap();
    // 玩家自己的行动不受世界观约束：冲突被禁也收得下推搡。
    let draft: ActionDraft =
        serde_json::from_value(json!({"intent":{"verb":"推搡"},"recipient":"r2"})).unwrap();
    let rev = w.avatar().unwrap().actions.revision;
    w.avatar_action("push", rev, &draft).unwrap();
    // 居民照样被禁。
    let err = common::run(
        &mut w,
        "r1",
        "g1",
        json!({"intent":{"verb":"推搡"},"recipient":"r2"}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("世界观禁止冲突对抗"), "{err}");
}
