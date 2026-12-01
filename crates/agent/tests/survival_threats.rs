use crate::support::*;

use kernel::{
    avatar::{Area, Surface, WalkMap},
    needs::NeedValues,
    weather::{WeatherRequest, WeatherRules},
};
use protocol::{
    PhysiologySwitches, SurvivalThreatKind, SurvivalThreatSeverity, WeatherKind, WeatherMode,
};
use serde_json::json;
use std::sync::Arc;

fn kind_label(kind: SurvivalThreatKind) -> &'static str {
    match kind {
        SurvivalThreatKind::Injury => "受伤",
        SurvivalThreatKind::Illness => "疾病",
        SurvivalThreatKind::Poison => "中毒",
        SurvivalThreatKind::Cold => "寒冷",
        SurvivalThreatKind::Danger => "危险",
    }
}

fn threats_world() -> kernel::World {
    let mut w = world();
    w.set_features(protocol::FeatureFlags {
        survival_threats_observation: true,
        ..Default::default()
    });
    w
}

fn block(w: &kernel::World) -> Option<protocol::SurvivalThreatsView> {
    let actor = w.actor("r1").unwrap();
    agent::observation::survival_threats_block(w, "r1", actor, false)
}

#[test]
fn injury_illness_and_poison_are_explicit_threats() {
    for (kind, expected) in [
        (
            protocol::BodyConditionKind::Injury,
            SurvivalThreatKind::Injury,
        ),
        (
            protocol::BodyConditionKind::Illness,
            SurvivalThreatKind::Illness,
        ),
        (
            protocol::BodyConditionKind::Poison,
            SurvivalThreatKind::Poison,
        ),
    ] {
        let mut w = threats_world();
        w.adjust_body(
            "r1",
            NeedValues {
                health: Some(40.0),
                ..Default::default()
            },
        )
        .unwrap();
        w.apply_condition("r1", kind, 2.0, "测试来源").unwrap();
        let block = block(&w).expect("应生成生存威胁区块");
        let threat = block
            .threats
            .iter()
            .find(|threat| threat.kind == expected)
            .expect("应包含对应威胁");
        assert_eq!(threat.severity, SurvivalThreatSeverity::Severe);
        assert!(!threat.approximate);
        assert!(threat.health_loss_per_hour.unwrap() > 0.0);
        assert!(block.message.contains("【生存威胁】"));
        assert!(block.message.contains(kind_label(expected)));
    }
}

#[test]
fn severe_is_not_assigned_from_approximate_cold_data() {
    let mut w = threats_world();
    w.walk_map = Some(Arc::new(WalkMap {
        outdoor_space: "outdoor".into(),
        surfaces: vec![Surface {
            locale: "loc_a".into(),
            space: "outdoor".into(),
            area: Area::Rect {
                min: [0.0, 0.0],
                max: [10.0, 10.0],
            },
        }],
        ..Default::default()
    }));
    let rules: WeatherRules = serde_json::from_str(include_str!(
        "../../kernel/tests/fixtures/weather_rules.json"
    ))
    .unwrap();
    w.enable_weather(rules, 7, "threat-weather".into()).unwrap();
    let revision = w.weather().unwrap().view.revision;
    w.set_weather(WeatherRequest {
        request_id: "snow".into(),
        expected_revision: revision,
        mode: WeatherMode::Fixed,
        kind: Some(WeatherKind::Snow),
    })
    .unwrap();
    w.set_physiology(PhysiologySwitches {
        weather: true,
        ..Default::default()
    });

    let block = block(&w).expect("雪天室外应有寒冷威胁");
    let cold = block
        .threats
        .iter()
        .find(|threat| threat.kind == SurvivalThreatKind::Cold)
        .expect("应包含寒冷威胁");
    assert_eq!(cold.severity, SurvivalThreatSeverity::Moderate);
    assert!(cold.approximate);
}

#[test]
fn a_fire_at_the_current_place_is_severe_danger() {
    let mut w = threats_world();
    w.enable_agent("r1").unwrap();
    let revision = w.actor("r1").unwrap().actions.revision;
    let drafts: Vec<protocol::ActionDraft> =
        serde_json::from_value(json!([{"intent":{"verb":"点火"},"action_id":"ignite"}])).unwrap();
    w.run_actions("r1", "ignite-test", revision, &drafts)
        .unwrap();
    w.step(10.0);
    assert!(!w.environment().fires.is_empty(), "应已点燃火灾");

    let block = block(&w).expect("火灾应生成危险威胁");
    let danger = block
        .threats
        .iter()
        .find(|threat| threat.kind == SurvivalThreatKind::Danger)
        .expect("应包含危险威胁");
    assert_eq!(danger.severity, SurvivalThreatSeverity::Severe);
    assert!(!danger.approximate);
    assert_eq!(danger.eta_minutes, Some(0.0));
}

#[test]
fn no_threats_means_no_block_and_autopilot_is_marked() {
    let mut w = threats_world();
    let (observed, _) = agent::observation::observe(&w, "r1", 0).unwrap();
    assert!(observed.get("survival_threats_block").is_none());

    w.apply_condition("r1", protocol::BodyConditionKind::Injury, 1.0, "擦伤")
        .unwrap();
    let actor = w.actor("r1").unwrap();
    let block =
        agent::observation::survival_threats_block(&w, "r1", actor, true).expect("应有威胁");
    assert!(block.autopilot_active);
    assert!(block.message.contains("当前正在自动处理吃喝"));
}

fn severe_world() -> kernel::World {
    let mut w = threats_world();
    w.set_features(protocol::FeatureFlags {
        survival_threats_observation: true,
        survival_threats_pre_assessment: true,
        survival_short_circuit: true,
        ..Default::default()
    });
    w.adjust_body(
        "r1",
        NeedValues {
            health: Some(40.0),
            ..Default::default()
        },
    )
    .unwrap();
    w.apply_condition("r1", protocol::BodyConditionKind::Injury, 2.0, "摔伤")
        .unwrap();
    w
}

fn pre_reflection(
    correction: bool,
    assessment: Option<serde_json::Value>,
) -> agent::conversation::ToolCall {
    let mut arguments = json!({
        "internal_thought": "先看伤势",
        "reflection": {
            "self_question": "伤要紧吗",
            "predicted_outcome": "先去乙地",
            "goal_alignment": "medium",
            "risk": "medium",
            "risk_note": "身上有伤",
            "alternative_considered": "先处理伤势",
            "correction_needed": correction
        },
        "decision": {"calls": [], "confidence": 0.8, "reason": "先按计划"}
    });
    if let Some(assessment) = assessment {
        arguments["survival_threat_assessment"] = assessment;
    }
    tool_call("pre", "submit_action_reflection", arguments)
}

fn draft_life(
    r: &mut agent::runtime::ResidentRuntime,
    w: &mut kernel::World,
) -> agent::runtime::AgentRequest {
    let q = life_request(r, w);
    assert!(reply_with(
        r,
        w,
        &q,
        "先去乙地",
        vec![tool_call(
            "draft",
            "run_actions",
            json!({"actions":[{"intent":{"verb":"前往","locale":"loc_b"}}]})
        )]
    ));
    request(r, w)
}

#[test]
fn pre_requires_survival_assessment_and_retries_once_after_ignoring_severe() {
    let mut w = severe_world();
    let mut r = runtime(&mut w, agent::budget::Limits::default());
    r.set_action_reflection("r1", true);
    let pre = draft_life(&mut r, &mut w);
    assert_eq!(pre.stamp.kind, protocol::RequestKind::ActionReflection);
    let body: serde_json::Value =
        serde_json::from_str(&pre.messages.last().unwrap().content).unwrap();
    assert!(body["observation"]["survival_threats_block"]["threats"]
        .as_array()
        .unwrap()
        .iter()
        .any(|threat| threat["severity"] == "severe"));
    assert!(pre.messages[0].content.contains("求生倾向排第一位"));
    let trace = r.drain_trace();
    assert!(trace
        .iter()
        .any(|record| record.event == "survival_priority_mode"));

    assert!(reply_with(
        &mut r,
        &mut w,
        &pre,
        "",
        vec![pre_reflection(false, None)]
    ));
    let retry = request(&mut r, &mut w);
    assert_eq!(retry.stamp.kind, protocol::RequestKind::ActionReflection);
    let body: serde_json::Value =
        serde_json::from_str(&retry.messages.last().unwrap().content).unwrap();
    assert!(body["survival_reminder"]
        .as_str()
        .is_some_and(|text| text.contains("忽略")));

    assert!(reply_with(
        &mut r,
        &mut w,
        &retry,
        "",
        vec![pre_reflection(false, None)]
    ));
    let trace = r.drain_trace();
    assert!(trace
        .iter()
        .any(|record| record.event == "survival_threat_ignored"));
}

#[test]
fn deferring_a_severe_threat_is_allowed_but_traced() {
    let mut w = severe_world();
    let mut r = runtime(&mut w, agent::budget::Limits::default());
    r.set_action_reflection("r1", true);
    let pre = draft_life(&mut r, &mut w);
    let assessment = json!({
        "threats_seen": [{"kind":"injury","severity":"severe","handled":false,"reason":"先去办事"}],
        "overall_decision": "defer_survival",
        "justification": "伤势暂时可控"
    });
    assert!(reply_with(
        &mut r,
        &mut w,
        &pre,
        "",
        vec![pre_reflection(false, Some(assessment))]
    ));
    let trace = r.drain_trace();
    assert!(trace
        .iter()
        .any(|record| record.event == "survival_deferred_with_severe"));
}

#[test]
fn claiming_handled_without_a_matching_action_is_traced() {
    let mut w = severe_world();
    let mut r = runtime(&mut w, agent::budget::Limits::default());
    r.set_action_reflection("r1", true);
    let pre = draft_life(&mut r, &mut w);
    let assessment = json!({
        "threats_seen": [{"kind":"injury","severity":"severe","handled":true,"reason":"我会处理"}],
        "overall_decision": "handle_survival",
        "justification": "先处理伤势"
    });
    assert!(reply_with(
        &mut r,
        &mut w,
        &pre,
        "",
        vec![pre_reflection(false, Some(assessment))]
    ));
    let trace = r.drain_trace();
    assert!(trace
        .iter()
        .any(|record| record.event == "survival_claimed_not_handled"));
}

fn post_v2(attribution: serde_json::Value, lesson: &str) -> agent::conversation::ToolCall {
    tool_call(
        "post-v2",
        "submit_post_review_v2",
        json!({
            "outcome_record": {
                "summary": "去了乙地",
                "prediction_accuracy": "accurate",
                "goal_progress": "advanced",
                "goal_note": "按计划推进",
                "unexpected_effects": [],
                "lesson": lesson,
                "confidence_delta": 0.0,
                "failure_attribution": attribution,
                "lesson_effectiveness": [],
                "misapplication_signal": null
            },
            "memory_candidate": {"text": "", "importance": 0.0, "tags": []}
        }),
    )
}

fn neglect_world() -> kernel::World {
    let mut w = severe_world();
    w.set_features(protocol::FeatureFlags {
        survival_threats_observation: true,
        survival_threats_pre_assessment: true,
        survival_short_circuit: true,
        survival_neglect_priority: true,
        survival_growth_boundary: true,
        growth: true,
        growth_post_review_v2: true,
        growth_pending_lessons: true,
        growth_consolidation_v2: true,
        ..Default::default()
    });
    w
}

#[test]
fn runtime_overrides_action_choice_when_survival_worsens_and_threat_is_unhandled() {
    let mut w = neglect_world();
    w.adjust_body(
        "r1",
        NeedValues {
            water: Some(40.0),
            ..Default::default()
        },
    )
    .unwrap();
    let mut r = runtime(&mut w, agent::budget::Limits::default());
    r.set_action_reflection("r1", true);
    let pre = draft_life(&mut r, &mut w);
    let assessment = json!({
        "threats_seen": [{"kind":"injury","severity":"severe","handled":false,"reason":"先去办事"}],
        "overall_decision": "defer_survival",
        "justification": "先完成当前计划"
    });
    assert!(reply_with(
        &mut r,
        &mut w,
        &pre,
        "",
        vec![pre_reflection(false, Some(assessment))]
    ));
    w.step(3.0);
    let mut snapshot = serde_json::to_value(w.snapshot()).unwrap();
    snapshot["actors"]["r1"]["needs"]["water"]["value"] = json!(10.0);
    w.restore_snapshot(serde_json::from_value(snapshot).unwrap())
        .unwrap();
    assert!(r.poll(&mut w, true).is_empty());
    let post = request(&mut r, &mut w);
    assert_eq!(post.stamp.kind, protocol::RequestKind::PostActionReviewV2);
    let accepted = reply_with(
        &mut r,
        &mut w,
        &post,
        "",
        vec![post_v2(
            json!({"kind":"action_choice","explanation":"先去乙地"}),
            "先完成当前计划",
        )],
    );
    assert!(accepted);
    let s = r.session("r1").unwrap();
    let outcome = s.outcome_records.last().expect("应记录 outcome");
    assert_eq!(
        outcome.failure_attribution.as_ref().unwrap().kind,
        protocol::FailureAttributionKind::SurvivalNeglect
    );
    assert!(
        s.pending_lessons.is_empty(),
        "primary survival_neglect 不写教训"
    );
    assert_eq!(s.survival_neglect_streak, 1);
    let trace = r.drain_trace();
    assert!(trace
        .iter()
        .any(|record| record.event == "survival_neglect_recorded"));
}

#[test]
fn survival_secondary_lesson_is_weighted_and_waits_for_consolidation() {
    use agent::session::Session;

    let mut s = Session::new(1, "r1", "先看伤势");
    s.lessons.insert(
        "l1".into(),
        protocol::LessonView {
            lesson_id: "l1".into(),
            text: "先处理眼前的事".into(),
            applicable_when: Vec::new(),
            not_applicable_when: Vec::new(),
            confidence: 0.5,
            evidence_for: Vec::new(),
            evidence_against: Vec::new(),
            usage_stats: Default::default(),
            status: protocol::LessonStatus::Candidate,
            created_at: 0.0,
            updated_at: 0.0,
            parent_lesson_id: None,
            generation: 0,
            origin: protocol::LessonOrigin::Direct,
            speculative: false,
        },
    );
    s.queue_survival_secondary("l1", "outcome:9", 10.0, true);
    assert_eq!(s.pending_lessons.len(), 1);
    assert!(s.pending_lessons[0].survival_context);
    assert_eq!(s.pending_lessons[0].importance, 0.5);
    assert_eq!(s.pending_revisions.len(), 1);
    assert!(s.pending_revisions[0].survival_context);
    assert!(s.needs_consolidation_v2);
    assert!(s.meta_learning_records.is_empty());
    assert_eq!(s.note_survival_neglect(), 1);
    assert_eq!(s.note_survival_neglect(), 2);
    assert_eq!(s.note_survival_neglect(), 3);
}

#[test]
fn a_light_condition_with_health_still_high_is_mild() {
    let mut w = threats_world();
    w.adjust_body(
        "r1",
        NeedValues {
            health: Some(90.0),
            ..Default::default()
        },
    )
    .unwrap();
    w.apply_condition("r1", protocol::BodyConditionKind::Illness, 1.0, "轻微着凉")
        .unwrap();
    let block = block(&w).unwrap();
    let illness = block
        .threats
        .iter()
        .find(|threat| threat.kind == SurvivalThreatKind::Illness)
        .unwrap();
    assert_eq!(illness.severity, SurvivalThreatSeverity::Mild);
    assert!(!illness.approximate);
}

#[test]
fn old_sessions_with_pre_reflection_off_are_migrated_on() {
    let mut w = world();
    let mut r = runtime(&mut w, agent::budget::Limits::default());
    assert!(!r.session("r1").unwrap().action_reflection);
    assert_eq!(r.migrate_action_reflection_enabled(), 1);
    assert!(r.session("r1").unwrap().action_reflection);
    assert_eq!(r.migrate_action_reflection_enabled(), 0);
}
