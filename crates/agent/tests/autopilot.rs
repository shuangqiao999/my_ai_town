use crate::support::*;

use agent::budget::Limits;
use kernel::{needs::NeedValues, props::Catalog, Topology, World};
use serde_json::{json, Value};

fn water_world(locale: &str) -> World {
    let mut data: Value = serde_json::from_str(include_str!("fixtures/two_places.json")).unwrap();
    data["props"] = json!([
        {
            "id": "water",
            "definition": "test:water@1",
            "locale": locale
        }
    ]);
    let catalog = Catalog::from_json(include_str!("fixtures/props.json")).unwrap();
    let mut w = World::new(
        Topology::from_json(&data.to_string(), &catalog).unwrap(),
        420.0,
        need_rules(),
    );
    w.spawn("r1", "阿树", "loc_a").unwrap();
    w.set_features(protocol::FeatureFlags {
        survival_autopilot_eat_drink: true,
        ..Default::default()
    });
    w
}

#[test]
fn autopilot_drinks_then_requests_only_a_short_thought() {
    let mut w = water_world("loc_a");
    let mut r = runtime(&mut w, Limits::default());
    w.adjust_body(
        "r1",
        NeedValues {
            water: Some(12.0),
            ..Default::default()
        },
    )
    .unwrap();

    assert!(
        r.poll(&mut w, true).is_empty(),
        "吃喝动作在运行器内直接提交"
    );
    let s = r.session("r1").unwrap();
    assert!(s.autopilot.active);
    assert!(s
        .pending
        .iter()
        .any(|p| matches!(p, agent::session::PendingTool::Actions { .. })));
    let trace = r.drain_trace();
    assert!(trace
        .iter()
        .any(|record| record.event == "autopilot_triggered"));
    assert!(trace.iter().any(|record| record.event == "autopilot_action"
        && record.data["action"]
            .as_str()
            .is_some_and(|a| a.contains("饮水"))));

    w.step(4.0);
    assert!(r.poll(&mut w, true).is_empty(), "结算动作后心声排到下一拍");
    let q = request(&mut r, &mut w);
    assert_eq!(q.stamp.kind, protocol::RequestKind::AutopilotThought);
    assert!(q.tools.is_empty(), "心声请求不能带工具");
    let body: Value = serde_json::from_str(&q.messages.last().unwrap().content).unwrap();
    assert!(body["completed_action"]
        .as_str()
        .is_some_and(|action| action.contains("饮水")));
    assert!(body["needs"].is_array());
    assert!(body.get("observation").is_none(), "不走生活观察与工具调用");
    assert!(w.actor("r1").unwrap().needs.water.value > 15.0);

    let long = "总算处理完吃喝，虽然只是自动完成，但现在可以继续做正事了。".repeat(2);
    assert!(reply_with(&mut r, &mut w, &q, &long, vec![]));
    let s = r.session("r1").unwrap();
    assert!(!s.autopilot.active);
    assert_eq!(s.autopilot_thoughts.len(), 1);
    assert_eq!(s.autopilot_thoughts[0].thought.chars().count(), 40);
    let trace = r.drain_trace();
    assert!(trace
        .iter()
        .any(|record| record.event == "autopilot_thought"));
    assert!(!trace.iter().any(|record| matches!(
        record.event.as_str(),
        "post_review" | "post_review_v2" | "meta_learning" | "consolidation_v2"
    )));
}

#[test]
fn critical_autopilot_waits_for_help_when_it_cannot_reach_supply() {
    let mut w = water_world("loc_b");
    let mut r = runtime(&mut w, Limits::default());
    w.adjust_body(
        "r1",
        NeedValues {
            water: Some(0.0),
            ..Default::default()
        },
    )
    .unwrap();

    assert!(r.poll(&mut w, true).is_empty());
    let s = r.session("r1").unwrap();
    assert!(s.autopilot.active);
    assert!(s
        .pending
        .iter()
        .any(|p| matches!(p, agent::session::PendingTool::Wait { .. })));
    let trace = r.drain_trace();
    assert!(trace.iter().any(|record| {
        record.event == "autopilot_critical_helpless"
            && record.data["reason"]
                .as_str()
                .is_some_and(|reason| reason.contains("无法移动"))
    }));
}

#[test]
fn a_failed_critical_action_falls_back_to_help_without_unpaired_history() {
    let mut w = water_world("loc_a");
    let mut r = runtime(&mut w, Limits::default());
    w.adjust_body(
        "r1",
        NeedValues {
            water: Some(0.0),
            ..Default::default()
        },
    )
    .unwrap();

    assert!(r.poll(&mut w, true).is_empty());
    let s = r.session("r1").unwrap();
    assert!(s
        .pending
        .iter()
        .any(|p| matches!(p, agent::session::PendingTool::Wait { .. })));
    let assistants: Vec<_> = s
        .messages
        .iter()
        .filter(|message| message.role == agent::conversation::Role::Assistant)
        .collect();
    assert_eq!(assistants.len(), 1, "失败的自动动作不能留下未配对调用");
    assert_eq!(assistants[0].calls[0].name, "wait_for");
    let trace = r.drain_trace();
    assert!(trace.iter().any(|record| {
        record.event == "autopilot_critical_helpless"
            && record.data["reason"]
                .as_str()
                .is_some_and(|reason| reason.contains("补给动作失败"))
    }));
}

#[test]
fn interrupted_route_hands_the_next_decision_back_to_the_model() {
    let mut w = water_world("loc_b");
    let mut r = runtime(&mut w, Limits::default());
    w.adjust_body(
        "r1",
        NeedValues {
            water: Some(12.0),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(r.poll(&mut w, true).is_empty());

    w.interrupt_actions("r1", "道路损坏");
    w.step(0.1);
    let q = request(&mut r, &mut w);
    assert_eq!(q.stamp.kind, protocol::RequestKind::Life);
    let s = r.session("r1").unwrap();
    assert!(!s.autopilot.active);
    assert!(s.autopilot.cooldown_until.is_some());
    let trace = r.drain_trace();
    assert!(trace.iter().any(|record| {
        record.event == "autopilot_interrupted" && record.data["reason"] == "补给动作失败"
    }));
}

#[test]
fn disabled_autopilot_leaves_the_decision_to_the_model() {
    let mut w = water_world("loc_a");
    w.set_features(protocol::FeatureFlags::default());
    let mut r = runtime(&mut w, Limits::default());
    w.adjust_body(
        "r1",
        NeedValues {
            water: Some(12.0),
            ..Default::default()
        },
    )
    .unwrap();

    let q = request(&mut r, &mut w);
    assert_eq!(q.stamp.kind, protocol::RequestKind::Life);
    assert!(!r.session("r1").unwrap().autopilot.active);
}

#[test]
fn disabling_the_feature_clears_an_active_autopilot() {
    let mut w = water_world("loc_a");
    let mut r = runtime(&mut w, Limits::default());
    w.adjust_body(
        "r1",
        NeedValues {
            water: Some(12.0),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(r.poll(&mut w, true).is_empty());
    assert!(r.session("r1").unwrap().autopilot.active);

    w.set_features(protocol::FeatureFlags::default());
    let _ = r.poll(&mut w, true);
    assert!(!r.session("r1").unwrap().autopilot.active);
    assert!(r
        .drain_trace()
        .iter()
        .any(|record| record.event == "autopilot_interrupted"
            && record.data["reason"] == "自动吃喝开关已关闭"));
}
