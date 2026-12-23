use crate::support::*;
use agent::{budget::Limits, runtime::ResidentRuntime};
use serde_json::json;

fn reviewing_runtime(w: &mut kernel::World) -> ResidentRuntime {
    let mut r = runtime(w, Limits::default());
    r.set_action_reflection("r1", true);
    r
}

fn consolidation_after_post_lesson(
) -> (kernel::World, ResidentRuntime, agent::runtime::AgentRequest) {
    let mut w = world();
    w.set_features(protocol::FeatureFlags {
        growth: true,
        growth_post_review_v2: true,
        growth_pending_lessons: true,
        growth_consolidation_v2: true,
        ..Default::default()
    });
    let mut r = reviewing_runtime(&mut w);
    let q = life_request(&mut r, &mut w);
    assert!(reply_with(
        &mut r,
        &mut w,
        &q,
        "先去乙地",
        vec![tool_call(
            "draft-move",
            "run_actions",
            json!({"actions":[{"intent":{"verb":"前往","locale":"loc_b"}}]})
        )]
    ));
    let review = request(&mut r, &mut w);
    let body: serde_json::Value =
        serde_json::from_str(&review.messages.last().unwrap().content).unwrap();
    let confirm = body["draft"]["calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|call| json!({"action_id": call["name"], "action_params": call["arguments"]}))
        .collect::<Vec<_>>();
    assert!(reply_with(
        &mut r,
        &mut w,
        &review,
        "",
        vec![reflection_call(confirm, false)]
    ));
    w.step(3.0);
    assert!(r.poll(&mut w, true).is_empty());
    let post = request(&mut r, &mut w);
    assert_eq!(post.stamp.kind, protocol::RequestKind::PostActionReviewV2);
    assert!(reply_with(
        &mut r,
        &mut w,
        &post,
        "",
        vec![tool_call(
            "post-v2",
            "submit_post_review_v2",
            json!({
                "outcome_record": {
                    "summary": "到了乙地",
                    "prediction_accuracy": "accurate",
                    "goal_progress": "advanced",
                    "goal_note": "按计划推进",
                    "unexpected_effects": [],
                    "lesson": "先确认状态再行动",
                    "confidence_delta": 0.05,
                    "failure_attribution": {"kind":"none","explanation":""},
                    "lesson_effectiveness": [],
                    "misapplication_signal": null
                },
                "memory_candidate": {"text":"", "importance":0.0, "tags":[]}
            })
        )]
    ));
    let consolidation = request(&mut r, &mut w);
    assert_eq!(
        consolidation.stamp.kind,
        protocol::RequestKind::ConsolidationV2
    );
    (w, r, consolidation)
}

fn reflection_call(
    calls: Vec<serde_json::Value>,
    correction: bool,
) -> agent::conversation::ToolCall {
    tool_call(
        "self-review",
        "submit_action_reflection",
        json!({
            "internal_thought": "先去乙地。",
            "reflection": {
                "self_question": "现在就走吗？",
                "predicted_outcome": "到乙地。",
                "goal_alignment": "high",
                "risk": "low",
                "risk_note": "没危险。",
                "alternative_considered": "无",
                "correction_needed": correction
            },
            "decision": {"calls": calls, "confidence": 0.9, "reason": "按计划走。"},
            "memory_note": ""
        }),
    )
}

fn reflection_call_with_goal(
    calls: Vec<serde_json::Value>,
    suggested_goal: &str,
) -> agent::conversation::ToolCall {
    tool_call(
        "self-review-goal",
        "submit_action_reflection",
        json!({
            "internal_thought": "先去乙地",
            "reflection": {
                "self_question": "现在就走吗？",
                "predicted_outcome": "会到乙地",
                "goal_alignment": "high",
                "risk": "low",
                "risk_note": "没有危险",
                "alternative_considered": "无",
                "correction_needed": false
            },
            "decision": {"calls": calls, "confidence": 0.9, "reason": "按计划走"},
            "memory_note": "",
            "should_register_goal": true,
            "suggested_goal": suggested_goal
        }),
    )
}

fn post_call(importance: f64) -> agent::conversation::ToolCall {
    tool_call(
        "post",
        "submit_post_review",
        json!({
            "outcome_record": {
                "summary": "到了乙地。",
                "prediction_accuracy": "accurate",
                "goal_progress": "advanced",
                "goal_note": "离目标更近了。",
                "unexpected_effects": [],
                "lesson": "先确认再走更稳。",
                "confidence_delta": 0.05
            },
            "memory_candidate": {"text": "先确认目的地再出发。", "importance": importance, "tags": ["goal"]}
        }),
    )
}

#[test]
fn accelerated_candidate_upgrades_with_a_second_helpful_result() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "先确认");
    let mut lesson = structured_lesson("l1", "先确认状态再行动");
    lesson.evidence_for.push(protocol::EvidenceRefView {
        event_id: "outcome:1".into(),
        tick: 1.0,
        outcome_id: "outcome:1".into(),
        note: "条件待补充".into(),
    });
    s.lessons.insert("l1".into(), lesson);
    assert!(s.record_lesson_effect_accelerated(
        "l1",
        protocol::LessonEffect::Helpful,
        "outcome:2",
        true,
        10.0
    ));
    let lesson = &s.lessons["l1"];
    assert_eq!(lesson.status, protocol::LessonStatus::Supported);
    assert!(lesson.confidence >= 0.5);
    assert_eq!(lesson.evidence_for.len(), 2);
}

#[test]
fn accelerated_candidate_does_not_upgrade_after_single_helpful() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "先确认");
    s.lessons
        .insert("l1".into(), structured_lesson("l1", "先确认状态再行动"));
    assert!(s.record_lesson_effect_accelerated(
        "l1",
        protocol::LessonEffect::Helpful,
        "outcome:1",
        true,
        10.0
    ));
    assert_eq!(s.lessons["l1"].status, protocol::LessonStatus::Candidate);
    assert_eq!(s.lessons["l1"].evidence_for.len(), 1);
}

#[test]
fn helpful_without_pre_applicability_does_not_add_evidence() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "先确认");
    let mut lesson = structured_lesson("l1", "先确认状态再行动");
    lesson.evidence_for.push(protocol::EvidenceRefView {
        event_id: "outcome:1".into(),
        tick: 1.0,
        outcome_id: "outcome:1".into(),
        note: "条件待补充".into(),
    });
    s.lessons.insert("l1".into(), lesson);
    assert!(s.record_lesson_effect_accelerated(
        "l1",
        protocol::LessonEffect::Helpful,
        "outcome:2",
        false,
        10.0
    ));
    let lesson = &s.lessons["l1"];
    assert_eq!(lesson.status, protocol::LessonStatus::Candidate);
    assert_eq!(lesson.evidence_for.len(), 1);
    assert_eq!(lesson.usage_stats.helpful, 1);
}

#[test]
fn accelerated_single_harmful_immediately_weakens() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "先确认");
    s.lessons
        .insert("l1".into(), structured_lesson("l1", "先确认状态再行动"));
    assert!(s.record_lesson_effect_accelerated(
        "l1",
        protocol::LessonEffect::Harmful,
        "outcome:1",
        false,
        10.0
    ));
    assert_eq!(s.lessons["l1"].status, protocol::LessonStatus::Weakened);
}

#[test]
fn accelerated_candidate_matures_without_counterexamples() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "先观察");
    s.lessons
        .insert("l1".into(), structured_lesson("l1", "先观察再行动"));
    // 还没到成熟时间，不动。
    assert_eq!(s.promote_matured_candidates(300.0, 300.0), 0);
    // 时间到了但从没被用过：不转正，避免纯靠时间升级。
    assert_eq!(s.promote_matured_candidates(301.0, 300.0), 0);
    assert_eq!(s.lessons["l1"].status, protocol::LessonStatus::Candidate);
    // 真正被用过一次（有用反馈）且没有反例，才转正。
    s.lessons.get_mut("l1").unwrap().usage_stats.helpful = 1;
    assert_eq!(s.promote_matured_candidates(301.0, 300.0), 1);
    let lesson = &s.lessons["l1"];
    assert_eq!(lesson.status, protocol::LessonStatus::Supported);
    assert!(lesson.confidence >= 0.5);
}

#[test]
fn consolidation_decays_cold_lessons_but_not_recently_used() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "经验会淡忘");
    let mut cold = structured_lesson("cold", "很久没用的经验");
    cold.status = protocol::LessonStatus::Supported;
    cold.confidence = 0.6;
    cold.updated_at = 1.0;
    s.lessons.insert("cold".into(), cold);
    let mut warm = structured_lesson("warm", "最近还在用的经验");
    warm.status = protocol::LessonStatus::Supported;
    warm.confidence = 0.6;
    warm.updated_at = 1.0;
    warm.usage_stats.last_referenced_at = Some(9000.0);
    s.lessons.insert("warm".into(), warm);
    // 整理触发遗忘曲线：冷教训掉一点置信度，刚被引用过的不动。
    s.apply_consolidation_v2("", Vec::new(), Vec::new(), Vec::new(), Vec::new(), 9000.0);
    assert!(s.lessons["cold"].confidence < 0.6);
    assert!(s.lessons["cold"].confidence >= 0.55);
    assert_eq!(s.lessons["warm"].confidence, 0.6);
}

#[test]
fn repeated_pending_candidate_upgrades_existing_lesson() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "先确认");
    let mut lesson = structured_lesson("l1", "先确认状态再行动");
    lesson.evidence_for.push(protocol::EvidenceRefView {
        event_id: "outcome:1".into(),
        tick: 1.0,
        outcome_id: "outcome:1".into(),
        note: "条件待补充".into(),
    });
    s.lessons.insert("l1".into(), lesson);
    s.pending_lessons.push(agent::session::PendingLesson {
        text: "先确认状态够再行动".into(),
        source_outcome_id: "outcome:2".into(),
        created_at: 2.0,
        applied: false,
        applied_at: None,
        repeated: 2,
        survival_context: false,
        importance: 1.0,
    });
    let created = s.candidate_lessons_from_pending(5.0, true);
    assert!(created.is_empty());
    let lesson = &s.lessons["l1"];
    assert_eq!(lesson.status, protocol::LessonStatus::Supported);
    assert_eq!(lesson.evidence_for.len(), 2);
}

#[test]
fn pre_lesson_usage_feedback_is_recorded() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "先确认");
    let lesson = structured_lesson("l1", "先确认状态再行动");
    let view: protocol::ActionReflectionView = serde_json::from_value(json!({
        "sim_minutes": 7.0,
        "clock": "D1 07:07",
        "internal_thought": "先用这条教训",
        "self_question": "适用吗",
        "predicted_outcome": "更稳",
        "goal_alignment": "high",
        "risk": "low",
        "risk_note": "无",
        "alternative_considered": "无",
        "correction_needed": false,
        "confidence": 0.8,
        "reason": "条件匹配",
        "memory_note": "",
        "referenced_lessons": [lesson],
        "lesson_applicability": [{
            "lesson_id": "l1",
            "verdict": "applicable",
            "matched_conditions": [],
            "reason": "情境匹配",
            "confidence": 0.8
        }],
        "lesson_usage_plan": [{
            "lesson_id": "l1",
            "usage": "direct_guidance",
            "how": "按它做"
        }]
    }))
    .unwrap();
    s.record_lesson_usage_feedback(&view, 7.0, 7);
    assert_eq!(s.lesson_usage_feedback.len(), 1);
    assert_eq!(
        s.lesson_usage_feedback[0].verdict,
        protocol::LessonApplicabilityVerdict::Applicable
    );
    assert_eq!(
        s.lesson_usage_feedback[0].usage,
        Some(protocol::LessonUsageKind::DirectGuidance)
    );
}

#[test]
fn consolidation_marks_low_quality_when_unknown_revisions_exceed_half() {
    let (mut w, mut r, consolidation) = consolidation_after_post_lesson();
    r.drain_trace();
    assert!(reply_with(
        &mut r,
        &mut w,
        &consolidation,
        "",
        vec![tool_call(
            "consolidation",
            "submit_consolidation_v2",
            json!({
                "consolidation_record": {
                    "period_summary": "整理",
                    "new_lessons": [{
                        "lesson_id": "valid-lesson",
                        "text": "先确认状态再行动",
                        "applicable_when": [],
                        "not_applicable_when": [],
                        "confidence": 0.6,
                        "generation": 0
                    }],
                    "lesson_revisions": [
                        {"lesson_id":"missing-one","action":"refine"},
                        {"lesson_id":"missing-two","action":"refine"}
                    ],
                    "meta_lessons": [],
                    "usage_updates": []
                }
            })
        )]
    ));
    let trace = r.drain_trace();
    assert!(trace
        .iter()
        .any(|record| record.event == "consolidation_low_quality"));
    assert!(trace
        .iter()
        .any(|record| record.event == "consolidation_skipped_revision"));
    assert!(r
        .session("r1")
        .unwrap()
        .lessons
        .contains_key("valid-lesson"));
}

#[test]
fn consolidation_does_not_mark_low_quality_at_half_unknown_revisions() {
    let (mut w, mut r, consolidation) = consolidation_after_post_lesson();
    r.drain_trace();
    assert!(reply_with(
        &mut r,
        &mut w,
        &consolidation,
        "",
        vec![tool_call(
            "consolidation",
            "submit_consolidation_v2",
            json!({
                "consolidation_record": {
                    "period_summary": "整理",
                    "new_lessons": [{
                        "lesson_id": "base-lesson",
                        "text": "原教训",
                        "applicable_when": [],
                        "not_applicable_when": [],
                        "confidence": 0.5,
                        "generation": 0
                    }],
                    "lesson_revisions": [
                        {"lesson_id":"base-lesson","action":"refine","new_text":"细化后的教训"},
                        {"lesson_id":"missing","action":"refine"}
                    ],
                    "meta_lessons": [],
                    "usage_updates": []
                }
            })
        )]
    ));
    let trace = r.drain_trace();
    assert!(!trace
        .iter()
        .any(|record| record.event == "consolidation_low_quality"));
    assert_eq!(
        r.session("r1").unwrap().lessons["base-lesson"].text,
        "细化后的教训"
    );
}

#[test]
fn reflection_growth_queues_consolidation_without_repeating() {
    let (mut w, mut r) = prepared();
    w.set_features(protocol::FeatureFlags {
        growth: true,
        growth_consolidation_v2: true,
        ..Default::default()
    });
    r.set_action_reflection("r1", true);
    let q = request(&mut r, &mut w);
    assert_eq!(q.stamp.kind, protocol::RequestKind::Reflection);
    let through = q
        .messages
        .iter()
        .find_map(|message| {
            serde_json::from_str::<serde_json::Value>(&message.content)
                .ok()?
                .pointer("/reflection_task/through")?
                .as_u64()
        })
        .unwrap();
    reply(
        &mut r,
        &mut w,
        &q,
        "reflect",
        json!({
            "through_event": through,
            "summary": "整理",
            "notes": [],
            "memory_writes": [{"text": "先看清再行动", "importance": 0.5, "tags": []}]
        }),
    );
    assert!(r.session("r1").unwrap().in_flight.is_some());
    let consolidation = request(&mut r, &mut w);
    assert_eq!(
        consolidation.stamp.kind,
        protocol::RequestKind::ConsolidationV2
    );
    assert!(r.poll(&mut w, true).is_empty(), "同一批不应重复排队");
}

#[test]
fn suggested_goal_forces_set_goal_and_clears_the_hint() {
    let mut w = world();
    w.set_features(protocol::FeatureFlags {
        goal_registration_guard: true,
        ..Default::default()
    });
    let mut r = reviewing_runtime(&mut w);
    let q = life_request(&mut r, &mut w);
    assert!(reply_with(
        &mut r,
        &mut w,
        &q,
        "先去乙地",
        vec![tool_call(
            "draft-move",
            "run_actions",
            json!({"actions":[{"intent":{"verb":"前往","locale":"loc_b"}}]})
        )]
    ));
    let review = request(&mut r, &mut w);
    assert_eq!(review.stamp.kind, protocol::RequestKind::ActionReflection);
    let body: serde_json::Value =
        serde_json::from_str(&review.messages.last().unwrap().content).unwrap();
    let confirm = body["draft"]["calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|call| json!({"action_id": call["name"], "action_params": call["arguments"]}))
        .collect::<Vec<_>>();
    assert!(reply_with(
        &mut r,
        &mut w,
        &review,
        "",
        vec![reflection_call_with_goal(confirm, "去公告栏看看")]
    ));
    r.set_action_reflection("r1", false);
    w.step(3.0);

    let q = life_request(&mut r, &mut w);
    let body: serde_json::Value =
        serde_json::from_str(&q.messages.last().unwrap().content).unwrap();
    assert!(body["intent_without_goal"]
        .as_array()
        .unwrap()
        .iter()
        .any(|hint| hint["intent"] == "去公告栏看看" && hint["confidence"] == "high"));
    assert!(reply_with(&mut r, &mut w, &q, "再想想", vec![]));

    let q = life_request(&mut r, &mut w);
    assert!(reply_with(&mut r, &mut w, &q, "再想想", vec![]));

    let q = life_request(&mut r, &mut w);
    let body: serde_json::Value =
        serde_json::from_str(&q.messages.last().unwrap().content).unwrap();
    assert!(body["goal_enforcement"]["message"]
        .as_str()
        .is_some_and(|text| text.contains("set_goal")));
    assert!(reply_with(
        &mut r,
        &mut w,
        &q,
        "",
        vec![tool_call(
            "set-goal",
            "set_goal",
            json!({
                "id": "notice-goal",
                "title": "去公告栏看看",
                "condition": {"kind":"action","verb":"前往","locale":"loc_b"},
                "status": "active"
            })
        )]
    ));
    assert!(r.session("r1").unwrap().goals.contains_key("notice-goal"));

    let q = life_request(&mut r, &mut w);
    let body: serde_json::Value =
        serde_json::from_str(&q.messages.last().unwrap().content).unwrap();
    assert!(!body
        .as_object()
        .is_some_and(|body| body.contains_key("intent_without_goal")
            || body.contains_key("goal_enforcement")));
}

#[test]
fn consolidation_accepts_legacy_lessons_and_assigns_ids() {
    let (mut w, mut r, consolidation) = consolidation_after_post_lesson();
    assert!(reply_with(
        &mut r,
        &mut w,
        &consolidation,
        "",
        vec![tool_call(
            "consolidation",
            "submit_consolidation_v2",
            json!({
                "consolidation_record": {
                    "period_summary": "旧整理摘要".repeat(80),
                    "lessons": [
                        {"text": "沙滩没有物资，去码头找", "evidence": "搜遍沙滩", "confidence": 0.6, "tags": []}
                    ],
                    "lesson_revisions": [],
                    "meta_lessons": [],
                    "usage_updates": []
                }
            })
        )]
    ));
    let session = r.session("r1").unwrap();
    assert!(!session.lessons.is_empty());
    let lesson = session
        .lessons
        .values()
        .find(|lesson| lesson.text.contains("沙滩没有物资"))
        .unwrap();
    assert!(!lesson.lesson_id.is_empty());
    assert_eq!(lesson.origin, protocol::LessonOrigin::Direct);
    assert_eq!(lesson.status, protocol::LessonStatus::Candidate);
    assert!(session.consolidation_records.iter().any(|record| record
        .new_lessons
        .iter()
        .any(|lesson| lesson.text.contains("沙滩没有物资"))));
    assert!(r
        .drain_trace()
        .iter()
        .any(|record| record.event == "consolidation_v2_lenient"));
}

#[test]
fn invalid_consolidation_gets_one_repair_request() {
    let (mut w, mut r, consolidation) = consolidation_after_post_lesson();
    assert!(reply_with(
        &mut r,
        &mut w,
        &consolidation,
        "",
        vec![tool_call(
            "wrong-tool",
            "submit_post_review_v2",
            json!({"outcome_record": {}})
        )]
    ));
    let repair = request(&mut r, &mut w);
    assert_eq!(repair.stamp.kind, protocol::RequestKind::ConsolidationV2);
    let body: serde_json::Value =
        serde_json::from_str(&repair.messages.last().unwrap().content).unwrap();
    assert!(body["repair"]["error"]
        .as_str()
        .is_some_and(|error| !error.is_empty()));
    assert!(r.session("r1").unwrap().consolidation_repair_done);
}

#[test]
fn post_lesson_queues_consolidation_and_clears_after_reply() {
    let mut w = world();
    w.set_features(protocol::FeatureFlags {
        growth: true,
        growth_post_review_v2: true,
        growth_pending_lessons: true,
        growth_consolidation_v2: true,
        ..Default::default()
    });
    let mut r = reviewing_runtime(&mut w);
    let q = life_request(&mut r, &mut w);
    assert!(reply_with(
        &mut r,
        &mut w,
        &q,
        "先去乙地",
        vec![tool_call(
            "draft-move",
            "run_actions",
            json!({"actions":[{"intent":{"verb":"前往","locale":"loc_b"}}]})
        )]
    ));
    let review = request(&mut r, &mut w);
    let body: serde_json::Value =
        serde_json::from_str(&review.messages.last().unwrap().content).unwrap();
    let confirm = body["draft"]["calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|call| json!({"action_id": call["name"], "action_params": call["arguments"]}))
        .collect::<Vec<_>>();
    assert!(reply_with(
        &mut r,
        &mut w,
        &review,
        "",
        vec![reflection_call(confirm, false)]
    ));
    w.step(3.0);
    assert!(r.poll(&mut w, true).is_empty());
    let post = request(&mut r, &mut w);
    assert_eq!(post.stamp.kind, protocol::RequestKind::PostActionReviewV2);
    assert!(reply_with(
        &mut r,
        &mut w,
        &post,
        "",
        vec![tool_call(
            "post-v2",
            "submit_post_review_v2",
            json!({
                "outcome_record": {
                    "summary": "到了乙地",
                    "prediction_accuracy": "accurate",
                    "goal_progress": "advanced",
                    "goal_note": "按计划推进",
                    "unexpected_effects": [],
                    "lesson": "先确认状态再行动",
                    "confidence_delta": 0.05,
                    "failure_attribution": {"kind":"none","explanation":""},
                    "lesson_effectiveness": [],
                    "misapplication_signal": null
                },
                "memory_candidate": {"text":"", "importance":0.0, "tags":[]}
            })
        )]
    ));
    assert!(r
        .session("r1")
        .unwrap()
        .in_flight
        .as_ref()
        .is_some_and(|stamp| stamp.kind == protocol::RequestKind::ConsolidationV2));
    let consolidation = request(&mut r, &mut w);
    assert_eq!(
        consolidation.stamp.kind,
        protocol::RequestKind::ConsolidationV2
    );
    let body: serde_json::Value =
        serde_json::from_str(&consolidation.messages.last().unwrap().content).unwrap();
    assert_eq!(body["pending_lessons"].as_array().unwrap().len(), 1);
    assert!(reply_with(
        &mut r,
        &mut w,
        &consolidation,
        "",
        vec![tool_call(
            "consolidation",
            "submit_consolidation_v2",
            json!({
                "consolidation_record": {
                    "period_summary": "整理",
                    "new_lessons": [],
                    "lesson_revisions": [],
                    "meta_lessons": [],
                    "usage_updates": []
                }
            })
        )]
    ));
    let s = r.session("r1").unwrap();
    assert!(s.pending_lessons.is_empty());
    assert!(!s.needs_consolidation_v2);
    assert_eq!(s.lessons.len(), 1);
}

#[test]
fn survival_neglect_does_not_start_meta_learning() {
    let mut w = world();
    w.set_features(protocol::FeatureFlags {
        growth: true,
        growth_post_review_v2: true,
        survival_short_circuit: true,
        ..Default::default()
    });
    let mut r = reviewing_runtime(&mut w);
    let q = life_request(&mut r, &mut w);
    assert!(reply_with(
        &mut r,
        &mut w,
        &q,
        "先去乙地",
        vec![tool_call(
            "draft-move",
            "run_actions",
            json!({"actions":[{"intent":{"verb":"前往","locale":"loc_b"}}]})
        )]
    ));
    let review = request(&mut r, &mut w);
    let body: serde_json::Value =
        serde_json::from_str(&review.messages.last().unwrap().content).unwrap();
    let confirm = body["draft"]["calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|call| json!({"action_id": call["name"], "action_params": call["arguments"]}))
        .collect::<Vec<_>>();
    assert!(reply_with(
        &mut r,
        &mut w,
        &review,
        "",
        vec![reflection_call(confirm, false)]
    ));
    w.step(3.0);
    assert!(r.poll(&mut w, true).is_empty());
    let post = request(&mut r, &mut w);
    assert_eq!(post.stamp.kind, protocol::RequestKind::PostActionReviewV2);
    assert!(reply_with(
        &mut r,
        &mut w,
        &post,
        "",
        vec![tool_call(
            "post-v2",
            "submit_post_review_v2",
            json!({
                "outcome_record": {
                    "summary": "犹豫太久",
                    "prediction_accuracy": "optimistic",
                    "goal_progress": "stalled",
                    "goal_note": "没去喝水",
                    "unexpected_effects": [],
                    "lesson": "",
                    "confidence_delta": -0.2,
                    "failure_attribution": {"kind":"survival_neglect","explanation":"进入紧急档后仍在评估"},
                    "lesson_effectiveness": [],
                    "misapplication_signal": null
                },
                "memory_candidate": {"text":"", "importance":0.0, "tags":[]}
            })
        )]
    ));
    let s = r.session("r1").unwrap();
    assert!(s.behavior.survival_priority_rounds > 0);
    assert!(s.meta_learning_records.is_empty());
}

#[test]
fn a_reviewed_action_gets_a_post_review_and_writes_an_outcome() {
    let mut w = world();
    w.set_features(protocol::FeatureFlags {
        growth: true,
        growth_meta_guard: true,
        ..Default::default()
    });
    let mut r = reviewing_runtime(&mut w);
    let q = life_request(&mut r, &mut w);
    assert!(reply_with(
        &mut r,
        &mut w,
        &q,
        "先去乙地。",
        vec![tool_call(
            "draft-move",
            "run_actions",
            json!({"actions":[{"intent":{"verb":"前往","locale":"loc_b"}}]})
        )]
    ));
    let review = request(&mut r, &mut w);
    assert_eq!(review.stamp.kind, protocol::RequestKind::ActionReflection);
    let body: serde_json::Value =
        serde_json::from_str(&review.messages.last().unwrap().content).unwrap();
    let confirm = body["draft"]["calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|call| json!({"action_id": call["name"], "action_params": call["arguments"]}))
        .collect::<Vec<_>>();
    assert!(reply_with(
        &mut r,
        &mut w,
        &review,
        "",
        vec![reflection_call(confirm, false)]
    ));

    w.step(3.0);
    assert_eq!(w.actor("r1").unwrap().locus.locale, "loc_b");
    assert!(r.poll(&mut w, true).is_empty(), "先结算动作并登记事后评估");
    assert!(r.session("r1").unwrap().behavior.successful_outcomes >= 1);
    let post = request(&mut r, &mut w);
    assert_eq!(post.stamp.kind, protocol::RequestKind::PostActionReview);
    assert!(reply_with(&mut r, &mut w, &post, "", vec![post_call(0.6)]));
    let s = r.session("r1").unwrap();
    assert_eq!(s.outcome_records.len(), 1);
    assert_eq!(
        s.outcome_records[0].prediction_accuracy,
        protocol::PredictionAccuracy::Accurate
    );
    assert!(s
        .memory_candidates
        .iter()
        .any(|c| c.importance >= 0.3 && !c.text.is_empty()));
}

#[test]
fn consolidation_writes_consolidated_memory_and_marks_calibration() {
    use agent::notebook::{apply_reflection, ReflectionBatch, ReflectionUpdate};
    use agent::session::Session;
    let w = world();
    let mut s = Session::new(1, "r1", "先确认再走。");
    s.notebook.request = Some(ReflectionBatch {
        from: 0,
        through: 1,
        day: 0,
        event_ids: vec![1],
        reason: "测试整理".into(),
    });
    let update: ReflectionUpdate = serde_json::from_value(json!({
        "through_event": 1,
        "summary": "先确认再走更稳。",
        "notes": [],
        "memory_writes": [{"text": "先确认目的地再出发。", "importance": 0.7, "tags": ["goal"]}],
        "lessons": [],
        "relationship_updates": [],
        "self_model_update": {"strengths": ["谨慎"], "weaknesses": [], "identity_note": "我做事先想清楚。"},
        "goal_adjustment": {"needed": false, "reason": "", "suggested_long_term_goals": []}
    }))
    .unwrap();
    apply_reflection(&w, &mut s, update).unwrap();
    assert!(s
        .memory
        .records
        .iter()
        .any(|m| m.source == protocol::EvidenceSource::Consolidated && m.importance > 0.0));
    assert!(s.needs_calibration);
    assert!(!s.self_model.strengths.is_empty());
}

#[test]
fn a_chat_speech_gets_reflection_and_post_review() {
    use protocol::InteractionCommand;
    let mut w = world();
    let mut r = reviewing_runtime(&mut w);
    w.spawn("r2", "小禾", "loc_a").unwrap();
    w.enable_agent("r2").unwrap();
    let rev = w.actor("r1").unwrap().actions.revision;
    w.interact(
        "r1",
        "chat-offer",
        rev,
        &InteractionCommand::Offer {
            partner_id: "r2".into(),
            interaction: protocol::InteractionKind::Talk,
            message: "聊两句？".into(),
        },
    )
    .unwrap();
    let rev = w.actor("r2").unwrap().actions.revision;
    w.interact(
        "r2",
        "chat-accept",
        rev,
        &InteractionCommand::Reply {
            interaction_id: "chat-offer".into(),
            accept: true,
            message: "好".into(),
        },
    )
    .unwrap();
    let q = request(&mut r, &mut w);
    assert_eq!(q.stamp.kind, protocol::RequestKind::Chat);
    let say = tool_call(
        "say",
        "interact",
        json!({"operation":"say","interaction_id":"chat-offer","message":"边走边聊。"}),
    );
    assert!(reply_with(&mut r, &mut w, &q, "先打个招呼。", vec![say]));
    let review = request(&mut r, &mut w);
    assert_eq!(review.stamp.kind, protocol::RequestKind::ActionReflection);
    let body: serde_json::Value =
        serde_json::from_str(&review.messages.last().unwrap().content).unwrap();
    assert!(body["chat"].is_object(), "交谈自省要带当前对话");
    let confirm = json!([{
        "action_id": "interact",
        "action_params": {"operation":"say","interaction_id":"chat-offer","message":"边走边聊。"}
    }]);
    assert!(reply_with(
        &mut r,
        &mut w,
        &review,
        "",
        vec![reflection_call(confirm.as_array().unwrap().to_vec(), false)]
    ));
    let post = request(&mut r, &mut w);
    assert_eq!(post.stamp.kind, protocol::RequestKind::PostActionReview);
    assert!(reply_with(&mut r, &mut w, &post, "", vec![post_call(0.6)]));
    let s = r.session("r1").unwrap();
    assert_eq!(s.outcome_records.len(), 1);
    assert!(w.active_chat("r1").is_some());
}
#[test]
fn pending_lessons_trigger_consolidation_and_clear_after_it() {
    use agent::notebook::{apply_reflection, ReflectionBatch, ReflectionUpdate};
    use agent::session::Session;
    let w = world();
    let mut s = Session::new(1, "r1", "先确认状态够再动身");
    s.add_pending_lesson("先确认状态够再动身", "outcome:1", 1.0);
    s.notebook.request = Some(ReflectionBatch {
        from: 0,
        through: 1,
        day: 0,
        event_ids: vec![1],
        reason: "测试待整理教训".into(),
    });
    let update: ReflectionUpdate = serde_json::from_value(json!({
        "through_event": 1,
        "summary": "这一天只有日常动作。",
        "notes": []
    }))
    .unwrap();
    apply_reflection(&w, &mut s, update).unwrap();
    assert!(s.needs_consolidation_v2);

    let candidates = s.candidate_lessons_from_pending(10.0, false);
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].confidence, 0.3);
    assert!(candidates[0].speculative);
    s.apply_consolidation_v2("整理", candidates, Vec::new(), Vec::new(), Vec::new(), 10.0);
    assert!(s.pending_lessons.is_empty());
    assert!(!s.needs_consolidation_v2);
    assert_eq!(s.lessons.len(), 1);
}

/// 世界观护栏进学习管道：否认身份锚点的教训写不进教训库，整理记录只留真正写进去的；
/// 修正要写进教训库的文本被否认时整条修正跳过。
#[test]
fn worldview_guard_blocks_denied_lessons_in_consolidation_and_revision() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "先观察");
    s.worldview_anchors.name = "阿树".into();
    let record = s.apply_consolidation_v2(
        "整理",
        vec![
            structured_lesson("denied", "我不是阿树，我是别人"),
            structured_lesson("kept", "先确认状态再行动"),
        ],
        Vec::new(),
        Vec::new(),
        Vec::new(),
        10.0,
    );
    assert!(s.lessons.contains_key("kept"));
    assert!(!s.lessons.contains_key("denied"));
    assert_eq!(record.new_lessons.len(), 1);
    assert_eq!(record.new_lessons[0].lesson_id, "kept");
    let revision = protocol::LessonRevisionView {
        lesson_id: "kept".into(),
        action: protocol::LessonRevisionAction::Refine,
        source: protocol::LessonRevisionSource::Consolidation,
        new_applicable_when: Vec::new(),
        new_not_applicable_when: Vec::new(),
        new_text: Some("我不是阿树".into()),
        split_into: Vec::new(),
        merge_with: Vec::new(),
        new_confidence: None,
        rationale: String::new(),
        evidence: Vec::new(),
        survival_context: false,
    };
    assert!(s.revision_allowed(&revision).is_err());
}

#[test]
fn pending_candidates_skip_emotions_and_merge_similar_lessons() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "先观察");
    let mut existing = structured_lesson("l1", "先确认状态再行动");
    existing.evidence_for.push(protocol::EvidenceRefView {
        event_id: "outcome:1".into(),
        tick: 1.0,
        outcome_id: "outcome:1".into(),
        note: "条件待补充".into(),
    });
    s.lessons.insert("l1".into(), existing);
    s.pending_lessons.push(agent::session::PendingLesson {
        text: "先确认状态够再行动".into(),
        source_outcome_id: "outcome:2".into(),
        created_at: 2.0,
        applied: false,
        applied_at: None,
        repeated: 1,
        survival_context: false,
        importance: 1.0,
    });
    s.pending_lessons.push(agent::session::PendingLesson {
        text: "我有点累".into(),
        source_outcome_id: "outcome:3".into(),
        created_at: 2.0,
        applied: false,
        applied_at: None,
        repeated: 1,
        survival_context: false,
        importance: 1.0,
    });
    let candidates = s.candidate_lessons_from_pending(5.0, false);
    assert!(candidates.is_empty());
    assert_eq!(s.lessons["l1"].evidence_for.len(), 2);
    assert_eq!(s.lessons["l1"].status, protocol::LessonStatus::Supported);
}

#[test]
fn pending_similar_to_existing_lesson_folds_in_without_duplicate_or_float_id() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "先观察");
    s.lessons.insert(
        "l4".into(),
        structured_lesson(
            "l4",
            "到了饭点也不代表有人：进门前先探头看看柜台有没有人，没人就等一会儿或换个人问，别把希望押在\"这个点该有人\"上。",
        ),
    );
    // 反思留下的短引语和整理扩写版是同一教训：折进证据，不再多一条重复候选。
    s.pending_lessons.push(agent::session::PendingLesson {
        text: "到了饭点不代表有人，当面问之前先确认现场有没有人。".into(),
        source_outcome_id: "outcome:7".into(),
        created_at: 2.0,
        applied: false,
        applied_at: None,
        repeated: 1,
        survival_context: false,
        importance: 1.0,
    });
    s.pending_lessons.push(agent::session::PendingLesson {
        text: "查档案得说清楚查哪一类资料，不然半小时只是站在柜子前面。".into(),
        source_outcome_id: "outcome:8".into(),
        created_at: 2.0,
        applied: false,
        applied_at: None,
        repeated: 1,
        survival_context: false,
        importance: 1.0,
    });
    let candidates = s.candidate_lessons_from_pending(1890.5555555555538, false);
    assert_eq!(candidates.len(), 1);
    assert_eq!(s.lessons["l4"].evidence_for.len(), 1);
    assert_eq!(s.lessons["l4"].status, protocol::LessonStatus::Candidate);
    // 提升出来的教训 ID 用整数分钟，浮点尾数不该露在角色卡上。
    assert_eq!(candidates[0].lesson_id, "lesson:pending:1891:1");
}

#[test]
fn merge_revisions_skip_no_ops_and_keep_source_conditions() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "先观察");
    let mut source = structured_lesson("l_src", "到了饭点先看看柜台有没有人");
    source
        .applicable_when
        .push(eq_condition("activity", json!("找人问事")));
    s.lessons.insert("l_src".into(), source);
    s.lessons.insert(
        "l_other".into(),
        structured_lesson("l_other", "先确认状态再行动"),
    );
    let no_op = protocol::LessonRevisionView {
        lesson_id: "l_src".into(),
        action: protocol::LessonRevisionAction::Merge,
        source: protocol::LessonRevisionSource::Consolidation,
        new_applicable_when: Vec::new(),
        new_not_applicable_when: Vec::new(),
        new_text: None,
        split_into: Vec::new(),
        merge_with: Vec::new(),
        new_confidence: None,
        rationale: "看起来差不多".into(),
        evidence: Vec::new(),
        survival_context: false,
    };
    // 什么都没改的合并：跳过并记原因，原教训不动，也不克隆一条重复的出来。
    assert!(s.revision_allowed(&no_op).is_err());
    s.apply_consolidation_v2(
        "整理",
        Vec::new(),
        vec![no_op.clone()],
        Vec::new(),
        Vec::new(),
        20.0,
    );
    let skipped = s.revision_history.last().expect("应有跳过记录");
    assert_eq!(skipped.status, protocol::LessonRevisionStatus::Skipped);
    assert!(skipped.rationale.contains("没有产生变化"));
    assert_eq!(s.lessons["l_src"].status, protocol::LessonStatus::Candidate);
    assert!(!s.lessons.keys().any(|id| id.ends_with(":merged")));
    // 真合并：原教训与目标都退休，新教训沿用原教训的条件，记录里带上并入目标。
    let mut real = no_op;
    real.merge_with = vec!["l_other".into()];
    s.apply_consolidation_v2("整理", Vec::new(), vec![real], Vec::new(), Vec::new(), 30.0);
    let merged = s.lessons.get("l_src:merged").expect("合并后应有新教训");
    assert_eq!(
        merged.applicable_when,
        vec![eq_condition("activity", json!("找人问事"))]
    );
    assert_eq!(s.lessons["l_src"].status, protocol::LessonStatus::Retired);
    assert_eq!(s.lessons["l_other"].status, protocol::LessonStatus::Retired);
    let applied = s.revision_history.last().expect("应有应用记录");
    assert_eq!(applied.status, protocol::LessonRevisionStatus::Applied);
    assert_eq!(applied.merge_with, vec!["l_other".to_string()]);
}

#[test]
fn invalid_consolidation_revisions_are_rejected_individually() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "先观察");
    let mut rejected = structured_lesson("l1", "旧教训");
    rejected.status = protocol::LessonStatus::Rejected;
    s.lessons.insert("l1".into(), rejected);
    let mut revision = protocol::LessonRevisionView {
        lesson_id: "missing".into(),
        action: protocol::LessonRevisionAction::Refine,
        source: protocol::LessonRevisionSource::Consolidation,
        new_applicable_when: Vec::new(),
        new_not_applicable_when: Vec::new(),
        new_text: None,
        split_into: Vec::new(),
        merge_with: Vec::new(),
        new_confidence: None,
        rationale: String::new(),
        evidence: Vec::new(),
        survival_context: false,
    };
    assert!(s.revision_allowed(&revision).is_err());
    revision.lesson_id = "l1".into();
    assert!(s.revision_allowed(&revision).is_err());
    revision.action = protocol::LessonRevisionAction::Retire;
    assert!(s.revision_allowed(&revision).is_ok());
}

#[test]
fn consolidation_updates_bounded_mental_models() {
    use agent::notebook::{apply_reflection, ReflectionBatch, ReflectionUpdate};
    use agent::session::Session;
    let mut w = world();
    w.spawn("r2", "小禾", "loc_a").unwrap();
    let mut s = Session::new(1, "r1", "先观察再判断");
    s.notebook.request = Some(ReflectionBatch {
        from: 0,
        through: 1,
        day: 0,
        event_ids: vec![1],
        reason: "测试心智模型".into(),
    });
    let update: ReflectionUpdate = serde_json::from_value(json!({
        "through_event": 1,
        "summary": "小禾像是在找水",
        "notes": [],
        "mental_model_updates": [{
            "target": "r2",
            "goal_guess": "在找水源",
            "goal_confidence": 0.7,
            "knowledge_guess": ["知道东边有井"],
            "trust": 0.2,
            "hostility": 0.1,
            "deception_risk": 0.2,
            "evidence": ["她反复看向水桶"]
        }]
    }))
    .unwrap();
    apply_reflection(&w, &mut s, update).unwrap();
    let model = &s.mental_models["r2"];
    assert_eq!(model.goal_guess, "在找水源");
    assert_eq!(model.goal_confidence, 0.7);
    assert!(s.needs_calibration);
}
#[test]
fn plan_steps_fail_forward_and_skip_dependents() {
    use agent::session::{Goal, GoalCondition, GoalStatus, PlanStep, PlanStepStatus, Session};
    use protocol::{ActionGroup, ActionResult, ActionStatus, GroupStatus};
    let mut s = Session::new(1, "r1", "按计划走");
    s.goals.insert(
        "build".into(),
        Goal {
            id: "build".into(),
            title: "修好棚子".into(),
            condition: GoalCondition::Action {
                verb: "修棚".into(),
                locale: "loc_a".into(),
            },
            status: GoalStatus::Active,
            next_steps: vec!["找木料".into(), "修棚".into()],
            plan_steps: vec![
                PlanStep {
                    id: "wood".into(),
                    title: "找木料".into(),
                    status: PlanStepStatus::Pending,
                    depends_on: None,
                    locale: Some("loc_b".into()),
                    verb: Some("采集".into()),
                    action_id: None,
                    minutes: Some(30.0),
                    fallback: "向邻居借".into(),
                },
                PlanStep {
                    id: "build".into(),
                    title: "修棚".into(),
                    status: PlanStepStatus::Pending,
                    depends_on: Some(0),
                    locale: Some("loc_a".into()),
                    verb: Some("修棚".into()),
                    action_id: None,
                    minutes: Some(60.0),
                    fallback: String::new(),
                },
            ],
            commitment: String::new(),
            reason: String::new(),
            created_at: 0.0,
            updated_at: 0.0,
            due_clock: None,
            evidence: vec![],
            source: String::new(),
            auto_filled: false,
        },
    );
    let group = ActionGroup {
        id: "g".into(),
        accepted_at: 0.0,
        actions: vec![],
        results: vec![ActionResult {
            action_id: "gather-1".into(),
            group_id: "g".into(),
            prop_id: None,
            verb: "采集".into(),
            started_at: Some(0.0),
            ended_at: 1.0,
            status: ActionStatus::Failed,
            changes: vec![],
            reason: Some("没有材料".into()),
            event_ids: vec![],
        }],
        status: GroupStatus::Failed,
    };
    assert!(s.advance_plan(&group, 1.0));
    let steps = &s.goals["build"].plan_steps;
    assert_eq!(steps[0].status, PlanStepStatus::Failed);
    assert_eq!(steps[1].status, PlanStepStatus::Skipped);
}

#[test]
fn pending_lessons_deduplicate_and_clear_when_the_related_action_runs() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "先问再行动");
    s.add_pending_lesson("先问问对方要不要，别想当然", "outcome:1", 1.0);
    s.add_pending_lesson("先问问对方要不要，别想当然", "outcome:2", 2.0);
    assert_eq!(s.pending_lessons.len(), 1);
    assert_eq!(s.pending_lessons[0].repeated, 2);

    let call = tool_call(
        "ask",
        "interact",
        json!({"operation":"say","message":"你要不要一起吃？"}),
    );
    s.mark_lessons_for_calls(&[call], 3.0);
    assert!(s.pending_lessons.is_empty());
}

fn structured_lesson(id: &str, text: &str) -> protocol::LessonView {
    protocol::LessonView {
        lesson_id: id.into(),
        text: text.into(),
        applicable_when: Vec::new(),
        not_applicable_when: Vec::new(),
        confidence: 0.5,
        evidence_for: Vec::new(),
        evidence_against: Vec::new(),
        usage_stats: Default::default(),
        status: protocol::LessonStatus::Candidate,
        created_at: 1.0,
        updated_at: 1.0,
        parent_lesson_id: None,
        generation: 0,
        origin: protocol::LessonOrigin::Direct,
        speculative: false,
    }
}

fn eq_condition(field: &str, value: serde_json::Value) -> protocol::LessonConditionView {
    serde_json::from_value(json!({
        "kind": "situation",
        "field": field,
        "operator": "==",
        "value": value
    }))
    .unwrap()
}

#[test]
fn applicable_lesson_needs_all_conditions_and_respects_counterexamples() {
    use agent::session::{LessonContextKind, Session};
    let mut s = Session::new(1, "r1", "先观察再行动");
    let mut lesson = structured_lesson("l1", "危险时先撤离");
    lesson.status = protocol::LessonStatus::Supported;
    lesson.applicable_when = vec![
        eq_condition("locale", json!("loc_a")),
        eq_condition("danger", json!(true)),
    ];
    lesson.not_applicable_when = vec![eq_condition("safe", json!(true))];
    s.lessons.insert("l1".into(), lesson);
    let matching = json!({"locale": "loc_a", "danger": true, "safe": false});
    assert_eq!(
        s.applicable_lessons_for_context(&matching, LessonContextKind::Main, None)
            .len(),
        1
    );
    let partial = json!({"locale": "loc_a", "danger": false, "safe": false});
    assert!(s
        .applicable_lessons_for_context(&partial, LessonContextKind::Main, None)
        .is_empty());
    let excluded = json!({"locale": "loc_a", "danger": true, "safe": true});
    assert!(s
        .applicable_lessons_for_context(&excluded, LessonContextKind::Main, None)
        .is_empty());
    let mut unknown = structured_lesson("l2", "未识别字段不猜");
    unknown.status = protocol::LessonStatus::Supported;
    unknown.applicable_when = vec![eq_condition("未出现字段", json!("x"))];
    s.lessons.insert("l2".into(), unknown);
    assert_eq!(
        s.applicable_lessons_for_context(&matching, LessonContextKind::Main, None)
            .len(),
        1
    );
    s.note_lesson_unapplied(&["l1".into()]);
    assert!(s.unapplied_lesson_summary(8, 2).is_empty());
    s.note_lesson_unapplied(&["l1".into()]);
    assert_eq!(s.unapplied_lesson_summary(8, 2).len(), 1);
    assert!(s.record_lesson_effect("l1", protocol::LessonEffect::Helpful, "o1", 20.0));
    assert!(s.unapplied_lesson_summary(8, 2).is_empty());
}

#[test]
fn plan_steps_require_two_to_four_steps() {
    use agent::session::Session;
    let mut w = world();
    w.set_features(protocol::FeatureFlags {
        goal_registration_guard: true,
        ..Default::default()
    });
    let mut s = Session::new(1, "r1", "按计划走");
    let step = |id: &str| json!({"id": id, "title": id});
    let goal = |title: &str, steps: Option<Vec<serde_json::Value>>| {
        let mut value = json!({
            "title": title,
            "condition": {"kind": "action", "verb": "前往", "locale": "loc_b"},
            "status": "active"
        });
        if let Some(steps) = steps {
            value["plan_steps"] = json!(steps);
        }
        value
    };
    assert!(call_value(
        &mut w,
        &mut s,
        "set_goal",
        goal("单步", Some(vec![step("a")]))
    )
    .is_err());
    assert!(call_value(
        &mut w,
        &mut s,
        "set_goal",
        goal(
            "太长",
            Some((0..5).map(|i| step(&format!("s{i}"))).collect())
        )
    )
    .is_err());
    let ok = call_value(
        &mut w,
        &mut s,
        "set_goal",
        goal("刚好", Some(vec![step("a"), step("b")])),
    );
    assert!(ok.is_ok(), "{ok:?}");
    assert!(call_value(&mut w, &mut s, "set_goal", goal("省略", None)).is_ok());
}

#[test]
fn merged_lessons_keep_one_canonical_entry_and_redirect_counts() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "先观察再行动");
    let mut first = structured_lesson("l1", "光看不动，信息隔一层");
    first.status = protocol::LessonStatus::Supported;
    first.confidence = 0.35;
    first.usage_stats.referenced = 2;
    let mut second = structured_lesson("l2", "只看不走没有进展");
    second.status = protocol::LessonStatus::Supported;
    s.lessons.insert("l1".into(), first);
    s.lessons.insert("l2".into(), second);
    s.note_lesson_unapplied(&["l1".into()]);
    let revision: protocol::LessonRevisionView = serde_json::from_value(json!({
        "lesson_id": "l1",
        "action": "merge",
        "new_text": "看完就行动，别原地打转",
        "merge_with": ["l2"],
        "new_confidence": 0.4,
        "evidence": ["outcome:1"]
    }))
    .unwrap();
    let update: protocol::LessonUsageUpdateView = serde_json::from_value(json!({
        "lesson_id": "l1",
        "helpful": 1
    }))
    .unwrap();
    s.apply_consolidation_v2(
        "合并同义教训",
        Vec::new(),
        vec![revision],
        Vec::new(),
        vec![update],
        10.0,
    );
    let canonical = s.canonical_lesson_id("l1");
    assert_ne!(canonical, "l1");
    assert_eq!(s.canonical_lesson_id("l2"), canonical);
    assert_eq!(s.lessons["l1"].status, protocol::LessonStatus::Retired);
    assert_eq!(s.lessons["l2"].status, protocol::LessonStatus::Retired);
    assert_eq!(s.lessons[&canonical].confidence, 0.4);
    assert_eq!(s.lessons[&canonical].usage_stats.referenced, 2);
    assert_eq!(s.lessons[&canonical].usage_stats.helpful, 1);
    assert_eq!(s.lesson_unapplied.get(&canonical), Some(&1));
    s.note_lesson_reference(&["l1".into()], 11.0);
    assert_eq!(s.lessons[&canonical].usage_stats.referenced, 3);
    assert_eq!(s.lessons["l1"].usage_stats.referenced, 2);
    assert_eq!(s.lesson_usage_feedback.last().unwrap().lesson_id, canonical);
    assert_eq!(
        s.revision_history
            .last()
            .unwrap()
            .after
            .as_ref()
            .unwrap()
            .confidence,
        0.4
    );
}

#[test]
fn nested_merges_flatten_alias_to_latest_canonical() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "先观察再行动");
    for (id, text) in [
        ("l1", "光看不动"),
        ("l2", "只看不走"),
        ("l3", "原地打转没进展"),
    ] {
        let mut lesson = structured_lesson(id, text);
        lesson.status = protocol::LessonStatus::Supported;
        s.lessons.insert(id.into(), lesson);
    }
    let merge = |lesson_id: &str, with: &str, text: &str| {
        serde_json::from_value::<protocol::LessonRevisionView>(json!({
            "lesson_id": lesson_id,
            "action": "merge",
            "new_text": text,
            "merge_with": [with],
            "new_confidence": 0.4,
            "evidence": ["outcome:1"]
        }))
        .unwrap()
    };
    s.apply_consolidation_v2(
        "第一次合并",
        Vec::new(),
        vec![merge("l1", "l2", "看完要行动")],
        Vec::new(),
        Vec::new(),
        10.0,
    );
    let first = s.canonical_lesson_id("l1");
    assert_ne!(first, "l1");
    s.apply_consolidation_v2(
        "第二次合并",
        Vec::new(),
        vec![merge(&first, "l3", "看完立刻行动或交谈")],
        Vec::new(),
        Vec::new(),
        20.0,
    );
    let latest = s.canonical_lesson_id("l1");
    assert_ne!(latest, first);
    assert_eq!(s.canonical_lesson_id("l2"), latest);
    assert_eq!(s.canonical_lesson_id("l3"), latest);
    assert_eq!(s.canonical_lesson_id(&first), latest);
    assert_eq!(s.lesson_merges.get("l1"), Some(&latest));
}

#[test]
fn lesson_effects_and_misapplication_update_structured_state() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "先问再动");
    s.lessons
        .insert("l1".into(), structured_lesson("l1", "先问再动"));
    assert!(s.record_lesson_effect("l1", protocol::LessonEffect::Harmful, "o1", 10.0));
    let lesson = &s.lessons["l1"];
    assert_eq!(lesson.usage_stats.harmful, 1);
    assert_eq!(lesson.status, protocol::LessonStatus::Weakened);
    assert!(lesson.confidence < 0.5);
    assert_eq!(lesson.evidence_against.len(), 1);
    assert!(s.mark_lesson_misapplied("l1", "o2", 11.0));
    assert_eq!(s.lessons["l1"].status, protocol::LessonStatus::Unstable);
}

#[test]
fn consolidation_v2_applies_revisions_usage_and_new_lessons() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "先观察再判断");
    s.lessons
        .insert("l1".into(), structured_lesson("l1", "陌生人不可信"));
    s.pending_revisions.push(protocol::LessonRevisionView {
        lesson_id: "l1".into(),
        action: protocol::LessonRevisionAction::Refine,
        source: protocol::LessonRevisionSource::Consolidation,
        new_applicable_when: vec![protocol::LessonConditionView {
            kind: protocol::LessonConditionKind::Situation,
            field: "alone".into(),
            operator: protocol::ConditionOperator::Equal,
            value: json!(true),
            description: String::new(),
        }],
        new_not_applicable_when: Vec::new(),
        new_text: Some("独自一人时先保持距离".into()),
        split_into: Vec::new(),
        merge_with: Vec::new(),
        new_confidence: Some(0.8),
        rationale: "多次经历".into(),
        evidence: vec!["e1".into()],
        survival_context: false,
    });
    s.pending_meta_lessons
        .push(structured_lesson("m1", "先分清情境再套用经验"));
    let record = s.apply_consolidation_v2(
        "整理",
        vec![structured_lesson("l2", "先确认再出发")],
        vec![protocol::LessonRevisionView {
            lesson_id: "l1".into(),
            action: protocol::LessonRevisionAction::Refine,
            source: protocol::LessonRevisionSource::Consolidation,
            new_applicable_when: vec![protocol::LessonConditionView {
                kind: protocol::LessonConditionKind::Situation,
                field: "alone".into(),
                operator: protocol::ConditionOperator::Equal,
                value: json!(true),
                description: String::new(),
            }],
            new_not_applicable_when: Vec::new(),
            new_text: Some("独自一人时先保持距离".into()),
            split_into: Vec::new(),
            merge_with: Vec::new(),
            new_confidence: Some(0.8),
            rationale: "多次经历".into(),
            evidence: vec!["e1".into()],
            survival_context: false,
        }],
        vec![structured_lesson("m1", "先分清情境再套用经验")],
        vec![protocol::LessonUsageUpdateView {
            lesson_id: "l1".into(),
            helpful: 2,
            neutral: 0,
            harmful: 0,
            new_status: None,
        }],
        20.0,
    );
    assert_eq!(s.lessons["l1"].text, "独自一人时先保持距离");
    assert_eq!(s.lessons["l1"].confidence, 0.8);
    assert_eq!(s.lessons["l1"].usage_stats.helpful, 2);
    assert!(s.lessons.contains_key("l2"));
    assert!(s.lessons.contains_key("m1"));
    assert!(s.pending_revisions.is_empty());
    assert!(s.pending_meta_lessons.is_empty());
    assert_eq!(record.new_lessons.len(), 1);
    assert_eq!(record.meta_lessons.len(), 1);
    assert_eq!(s.revision_history.len(), 2);
    assert_eq!(record.revision_history.len(), 2);
    assert!(record
        .revision_history
        .iter()
        .all(|history| history.status == protocol::LessonRevisionStatus::Applied));
    assert!(s.lessons["m1"].origin == protocol::LessonOrigin::Meta);
}

#[test]
fn lifecycle_audit_transitions_and_resets_the_period_counter() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "经验也要更新");
    s.lessons
        .insert("l1".into(), structured_lesson("l1", "旧经验"));
    let mut retired = structured_lesson("l2", "旧办法");
    retired.status = protocol::LessonStatus::Retired;
    s.lessons.insert("l2".into(), retired);
    s.lifecycle_periods = 3;
    assert!(s.lifecycle_due(3));
    let record = s.apply_lesson_lifecycle(
        "审计",
        vec![
            agent::growth::LessonTransition {
                lesson_id: "l1".into(),
                to_status: protocol::LessonStatus::Retired,
                reason: "过时".into(),
                evidence: vec!["e1".into()],
            },
            agent::growth::LessonTransition {
                lesson_id: "l2".into(),
                to_status: protocol::LessonStatus::Candidate,
                reason: "值得再试".into(),
                evidence: vec!["e2".into()],
            },
        ],
        30.0,
    );
    assert_eq!(s.lessons["l1"].status, protocol::LessonStatus::Retired);
    assert_eq!(s.lessons["l2"].status, protocol::LessonStatus::Candidate);
    assert_eq!(record.retired_lessons, vec!["l1".to_string()]);
    assert_eq!(record.revived_lessons, vec!["l2".to_string()]);
    assert_eq!(s.lifecycle_periods, 0);
    assert_eq!(s.last_lifecycle_run_at, Some(30.0));
    assert!(!s.lifecycle_due(3));
}

#[test]
fn lifecycle_time_trigger_does_not_need_a_consolidation_period() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "经验也要更新");
    assert!(s.lifecycle_time_due(1440.0, 1440.0, 3));
    s.last_lifecycle_run_at = Some(1440.0);
    assert!(!s.lifecycle_time_due(1500.0, 1440.0, 3));
    s.last_lifecycle_run_at = Some(0.0);
    s.note_lifecycle_failed(1500.0);
    assert!(!s.lifecycle_time_due(1505.0, 1440.0, 3));
    assert!(s.lifecycle_time_due(1510.0, 1440.0, 3));
}

#[test]
fn usage_records_keep_pre_and_post_sources_without_double_counting() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "用前用后都记");
    let lesson = structured_lesson("l1", "先确认再行动");
    s.lessons.insert("l1".into(), lesson);
    let usage = protocol::LessonUsageRecordView {
        lesson_id: "l1".into(),
        source: protocol::LessonUsageSource::Pre,
        verdict: protocol::LessonApplicabilityVerdict::Applicable,
        usage: Some(protocol::LessonUsageKind::DirectGuidance),
        effect: None,
        outcome_id: "pre:7".into(),
        note: String::new(),
        sim_minutes: 1.0,
        clock: "D1 07:00".into(),
    };
    s.lesson_usage_feedback.push(usage.clone());
    s.record_lesson_usage_post(
        "l1",
        protocol::LessonEffect::Helpful,
        "outcome:1",
        2.0,
        "有效",
        7,
    );
    s.record_lesson_usage_post(
        "l1",
        protocol::LessonEffect::Helpful,
        "outcome:1",
        2.0,
        "有效",
        7,
    );
    assert_eq!(s.lesson_usage_feedback.len(), 2);
    assert_eq!(
        s.lesson_usage_feedback[1].source,
        protocol::LessonUsageSource::Post
    );
    assert_eq!(
        s.lesson_usage_feedback[1].verdict,
        protocol::LessonApplicabilityVerdict::Applicable
    );
}

#[test]
fn meta_learning_queue_dedups_and_stops_at_the_period_quota() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "误用要复盘");
    let signal = protocol::MisapplicationSignalView {
        is_misapplication: true,
        source: protocol::MisapplicationSource::Explicit,
        misapplied_lesson_id: Some("l1".into()),
        why_misapplied: None,
        detail: "测试".into(),
    };
    s.queue_meta_learning("l1", signal.clone(), "outcome:1", 1.0);
    s.queue_meta_learning("l1", signal.clone(), "outcome:1", 1.0);
    assert_eq!(s.pending_meta_learning.len(), 1);
    assert!(s.meta_learning_quota_available(1));
    s.note_meta_learning_started();
    assert!(!s.meta_learning_quota_available(1));
    s.reset_meta_learning_period();
    assert!(s.meta_learning_quota_available(1));
}

#[test]
fn last_seen_is_updated_only_when_the_person_is_currently_visible() {
    use agent::session::Session;
    let mut w = world();
    w.spawn("r2", "小禾", "loc_a").unwrap();
    let mut s = Session::new(1, "r1", "看清谁在眼前");
    let seen = json!({"locale":"loc_a","people_here":[{"id":"r2","name":"小禾"}]});
    s.note_seen_people(&w, &seen, 455.0);
    assert_eq!(s.last_seen["r2"].locale, "loc_a");
    assert_eq!(s.last_seen["r2"].at, 455.0);

    let absent = json!({"locale":"loc_b","people_here":[]});
    s.note_seen_people(&w, &absent, 520.0);
    assert_eq!(s.last_seen["r2"].locale, "loc_a");
    assert_eq!(s.last_seen["r2"].at, 455.0);
}

fn lesson_condition(
    field: &str,
    operator: protocol::ConditionOperator,
    value: serde_json::Value,
) -> protocol::LessonConditionView {
    protocol::LessonConditionView {
        kind: protocol::LessonConditionKind::Situation,
        field: field.into(),
        operator,
        value,
        description: String::new(),
    }
}

fn lesson_revision(
    lesson_id: &str,
    action: protocol::LessonRevisionAction,
) -> protocol::LessonRevisionView {
    protocol::LessonRevisionView {
        lesson_id: lesson_id.into(),
        action,
        source: protocol::LessonRevisionSource::Consolidation,
        new_applicable_when: Vec::new(),
        new_not_applicable_when: Vec::new(),
        new_text: None,
        split_into: Vec::new(),
        merge_with: Vec::new(),
        new_confidence: None,
        rationale: String::new(),
        evidence: Vec::new(),
        survival_context: false,
    }
}

#[test]
fn calibration_trust_baseline_blends_new_mental_models_only_when_enabled() {
    use agent::notebook::{apply_reflection, ReflectionBatch, ReflectionUpdate};
    use agent::session::Session;
    let mut w = world();
    w.spawn("r2", "小禾", "loc_a").unwrap();
    let batch = || ReflectionBatch {
        from: 0,
        through: 1,
        day: 0,
        event_ids: vec![1],
        reason: "测试信任基线".into(),
    };
    let update = || -> ReflectionUpdate {
        serde_json::from_value(json!({
            "through_event": 1,
            "summary": "观察小禾",
            "notes": [],
            "mental_model_updates": [{
                "target": "r2", "goal_guess": "找水", "goal_confidence": 0.5,
                "knowledge_guess": [], "trust": 0.2, "hostility": 0.0,
                "deception_risk": 0.0, "evidence": []
            }]
        }))
        .unwrap()
    };
    let mut s = Session::new(1, "r1", "先观察");
    s.notebook.request = Some(batch());
    apply_reflection(&w, &mut s, update()).unwrap();
    assert_eq!(s.mental_models["r2"].trust, 0.2);

    w.set_features(protocol::FeatureFlags {
        growth: true,
        growth_calibration_feedback: true,
        ..Default::default()
    });
    let mut s = Session::new(1, "r1", "先观察");
    s.personality.trust_baseline = 0.8;
    s.notebook.request = Some(batch());
    apply_reflection(&w, &mut s, update()).unwrap();
    // 0.5*0.2 + 0.5*(2*0.8-1) = 0.4
    assert!((s.mental_models["r2"].trust - 0.4).abs() < 1e-6);
}

#[test]
fn calibration_failures_retry_twice_then_give_up() {
    let (mut w, mut r, consolidation) = consolidation_after_post_lesson();
    assert!(reply_with(
        &mut r,
        &mut w,
        &consolidation,
        "",
        vec![tool_call(
            "consolidation",
            "submit_consolidation_v2",
            json!({
                "consolidation_record": {
                    "period_summary": "整理",
                    "new_lessons": [{
                        "lesson_id":"l1","text":"先确认再走",
                        "applicable_when":[{"kind":"situation","field":"locale","operator":"==","value":"loc_a"}],
                        "not_applicable_when":[],"confidence":0.6,"generation":0
                    }],
                    "lesson_revisions": [], "meta_lessons": [], "usage_updates": []
                }
            })
        )]
    ));
    r.drain_trace();
    for attempt in 1..=3 {
        let q = request(&mut r, &mut w);
        assert_eq!(
            q.stamp.kind,
            protocol::RequestKind::Calibration,
            "第 {attempt} 次校准请求"
        );
        assert!(reply_with(
            &mut r,
            &mut w,
            &q,
            "",
            vec![tool_call(
                "bad-calibration",
                "submit_calibration",
                json!({})
            )]
        ));
    }
    let s = r.session("r1").unwrap();
    assert_eq!(s.calibration_failures, 0);
    assert!(!s.needs_calibration);
    let trace = r.drain_trace();
    assert!(trace
        .iter()
        .any(|record| record.event == "calibration_gave_up"));
    let rest = r.poll(&mut w, true);
    assert!(rest
        .iter()
        .all(|q| q.stamp.kind != protocol::RequestKind::Calibration));
}

#[test]
fn successful_outcomes_resets_each_meta_learning_period() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "先观察再判断");
    s.behavior.successful_outcomes = 5;
    s.behavior.lifetime_successful_outcomes = 12;
    s.meta_learning_period_count = 2;
    s.reset_meta_learning_period();
    assert_eq!(s.behavior.successful_outcomes, 0);
    assert_eq!(s.meta_learning_period_count, 0);
    // 元学习门槛看终身累计的成功数，不随整理周期清零。
    assert_eq!(s.behavior.lifetime_successful_outcomes, 12);
}

#[test]
fn lessons_are_capped_and_prune_keeps_pinned_ones() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "经验有上限");
    for i in 0..46 {
        let mut lesson = structured_lesson(&format!("l{i}"), &format!("第 {i} 条经验先确认再行动"));
        lesson.status = protocol::LessonStatus::Supported;
        lesson.confidence = 0.7;
        lesson.updated_at = f64::from(i);
        s.lessons.insert(lesson.lesson_id.clone(), lesson);
    }
    let mut dead = structured_lesson("dead", "已经过时的旧经验");
    dead.status = protocol::LessonStatus::Retired;
    s.lessons.insert("dead".into(), dead);
    s.meta_unstable_flags.insert("dead".into());
    let mut pinned = structured_lesson("pinned", "正在修正的旧经验");
    pinned.status = protocol::LessonStatus::Retired;
    s.lessons.insert("pinned".into(), pinned);
    s.pending_revisions.push(lesson_revision(
        "pinned",
        protocol::LessonRevisionAction::Refine,
    ));
    s.pending_revisions.push(lesson_revision(
        "ghost",
        protocol::LessonRevisionAction::Refine,
    ));
    let mut candidate = structured_lesson("cand", "还没验证的新经验");
    candidate.status = protocol::LessonStatus::Candidate;
    s.lessons.insert("cand".into(), candidate);
    assert_eq!(s.lessons.len(), 49);
    s.prune_lessons(100.0);
    assert_eq!(s.lessons.len(), 48);
    assert!(!s.lessons.contains_key("dead"));
    assert!(s.lessons.contains_key("pinned"));
    assert!(s.lessons.contains_key("cand"));
    assert!(!s.meta_unstable_flags.contains("dead"));
    assert!(s.pending_revisions.iter().all(|r| r.lesson_id == "pinned"));
}

#[test]
fn lesson_status_transitions_are_checked_and_retired_lessons_stay_put() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "状态守规矩");
    let mut retired = structured_lesson("old", "已经退休的经验");
    retired.status = protocol::LessonStatus::Retired;
    s.lessons.insert("old".into(), retired);
    assert!(!s.mark_lesson_misapplied("old", "o1", 10.0));
    assert_eq!(s.lessons["old"].status, protocol::LessonStatus::Retired);

    let mut candidate = structured_lesson("c", "候选中先确认");
    candidate.status = protocol::LessonStatus::Candidate;
    candidate.confidence = 0.3;
    candidate.applicable_when = vec![lesson_condition(
        "locale",
        protocol::ConditionOperator::Equal,
        json!("loc_a"),
    )];
    s.lessons.insert("c".into(), candidate);
    s.apply_consolidation_v2(
        "整理",
        Vec::new(),
        Vec::new(),
        Vec::new(),
        vec![
            // 一句话不能把候选升成已支持。
            protocol::LessonUsageUpdateView {
                lesson_id: "c".into(),
                helpful: 1,
                neutral: 0,
                harmful: 0,
                new_status: Some(protocol::LessonStatus::Supported),
            },
            // 已经退休的不能被整理统计标成不稳。
            protocol::LessonUsageUpdateView {
                lesson_id: "old".into(),
                helpful: 0,
                neutral: 1,
                harmful: 1,
                new_status: Some(protocol::LessonStatus::Unstable),
            },
        ],
        20.0,
    );
    assert_eq!(s.lessons["c"].status, protocol::LessonStatus::Candidate);
    assert_eq!(s.lessons["old"].status, protocol::LessonStatus::Retired);

    s.lessons.get_mut("c").unwrap().status = protocol::LessonStatus::Weakened;
    s.apply_lesson_lifecycle(
        "审计",
        vec![
            agent::growth::LessonTransition {
                lesson_id: "c".into(),
                to_status: protocol::LessonStatus::Supported,
                reason: String::new(),
                evidence: Vec::new(),
            },
            agent::growth::LessonTransition {
                lesson_id: "old".into(),
                to_status: protocol::LessonStatus::Unstable,
                reason: String::new(),
                evidence: Vec::new(),
            },
        ],
        30.0,
    );
    assert_eq!(s.lessons["c"].status, protocol::LessonStatus::Weakened);
    assert_eq!(s.lessons["old"].status, protocol::LessonStatus::Retired);
}

#[test]
fn lessons_for_context_filters_status_conditions_and_quota() {
    use agent::session::{LessonContextKind, Session};
    let mut s = Session::new(1, "r1", "带着教训走路");
    let mut supported = structured_lesson("supported", "在甲地饮水桶旁先确认再喝水");
    supported.status = protocol::LessonStatus::Supported;
    supported.confidence = 0.8;
    supported.applicable_when = vec![lesson_condition(
        "locale",
        protocol::ConditionOperator::Equal,
        json!("loc_a"),
    )];
    let mut blocked = structured_lesson("blocked", "阴天不出门");
    blocked.status = protocol::LessonStatus::Supported;
    blocked.confidence = 0.9;
    blocked.not_applicable_when = vec![lesson_condition(
        "locale",
        protocol::ConditionOperator::Equal,
        json!("loc_a"),
    )];
    let mut unstable = structured_lesson("unstable", "别靠近水源");
    unstable.status = protocol::LessonStatus::Unstable;
    unstable.confidence = 0.9;
    let mut weakened = structured_lesson("weakened", "先观察再动");
    weakened.status = protocol::LessonStatus::Weakened;
    let mut candidate = structured_lesson("candidate", "在甲地先试试看水桶");
    candidate.status = protocol::LessonStatus::Candidate;
    candidate.confidence = 0.3;
    let mut meta = structured_lesson("meta", "先分清情境再套用经验");
    meta.origin = protocol::LessonOrigin::Meta;
    meta.status = protocol::LessonStatus::Supported;
    meta.confidence = 0.9;
    let mut speculative = structured_lesson("spec", "凭空的经验");
    speculative.speculative = true;
    speculative.status = protocol::LessonStatus::Candidate;
    for lesson in [
        supported,
        blocked,
        unstable,
        weakened,
        candidate,
        meta,
        speculative,
    ] {
        s.lessons.insert(lesson.lesson_id.clone(), lesson);
    }
    for i in 0..4 {
        let mut extra = structured_lesson(&format!("extra{i}"), &format!("甲地第 {i} 条候选"));
        extra.status = protocol::LessonStatus::Candidate;
        extra.confidence = 0.4;
        s.lessons.insert(extra.lesson_id.clone(), extra);
    }
    let observation = json!({"locale":"loc_a","body":{"water":{"value":40.0}}});
    let main = s.lessons_for_context(&observation, 6, LessonContextKind::Main, None);
    let main_ids: Vec<&str> = main.iter().map(|l| l.lesson_id.as_str()).collect();
    assert!(main_ids.contains(&"supported"));
    assert!(
        !main_ids.contains(&"blocked"),
        "not_applicable_when 命中的要排除"
    );
    assert!(!main_ids.contains(&"unstable"));
    assert!(!main_ids.contains(&"weakened"));
    assert!(!main_ids.contains(&"meta"), "主决策不带元教训");
    assert!(!main_ids.contains(&"spec"), "主决策不带无条件的猜测教训");
    assert!(
        main.iter()
            .filter(|lesson| lesson.status == protocol::LessonStatus::Candidate)
            .count()
            <= 2,
        "候选教训最多两条"
    );
    let pre = s.lessons_for_context(&observation, 10, LessonContextKind::PreReflection, None);
    let pre_ids: Vec<&str> = pre.iter().map(|l| l.lesson_id.as_str()).collect();
    assert!(pre_ids.contains(&"meta"));
    assert!(pre_ids.contains(&"spec"));
    assert!(!pre_ids.contains(&"blocked"));
    assert!(!pre_ids.contains(&"unstable"));
}

#[test]
fn lesson_similar_does_not_merge_short_or_unrelated_texts() {
    use agent::session::Session;
    let mut s = Session::new(1, "r1", "别乱合并");
    s.add_pending_lesson("先确认状态再行动", "o1", 1.0);
    s.add_pending_lesson("先确认状态再行动吧", "o2", 2.0);
    assert_eq!(s.pending_lessons.len(), 1);
    assert_eq!(s.pending_lessons[0].repeated, 2);
    s.add_pending_lesson("先确认", "o3", 3.0);
    assert_eq!(s.pending_lessons.len(), 2);
    s.add_pending_lesson("先确认状态再行动", "o4", 4.0);
    assert_eq!(s.pending_lessons.len(), 2);
    assert_eq!(s.pending_lessons[0].repeated, 3);
}

fn reflection_call_with_lessons(
    calls: Vec<serde_json::Value>,
    referenced: Vec<&str>,
) -> agent::conversation::ToolCall {
    let applicability: Vec<serde_json::Value> = referenced
        .iter()
        .map(|id| {
            json!({
                "lesson_id": id,
                "verdict": "applicable",
                "matched_conditions": [],
                "reason": "情境匹配",
                "confidence": 0.9
            })
        })
        .collect();
    let usage: Vec<serde_json::Value> = referenced
        .iter()
        .map(|id| json!({"lesson_id": id, "usage": "direct_guidance", "how": "照做"}))
        .collect();
    tool_call(
        "self-review-lessons",
        "submit_action_reflection",
        json!({
            "internal_thought": "按经验来。",
            "reflection": {
                "self_question": "眼下符合条件吗？",
                "predicted_outcome": "更稳。",
                "goal_alignment": "high",
                "risk": "low",
                "risk_note": "没危险。",
                "alternative_considered": "无",
                "correction_needed": false
            },
            "decision": {"calls": calls, "confidence": 0.9, "reason": "按计划来。"},
            "memory_note": "",
            "referenced_lesson_ids": referenced,
            "lesson_applicability": applicability,
            "lesson_usage_plan": usage
        }),
    )
}

#[test]
fn closed_loop_injects_filtered_lessons_and_ignores_unreferenced_effects() {
    let mut w = world();
    w.set_features(protocol::FeatureFlags {
        growth: true,
        growth_post_review_v2: true,
        growth_pre_reflection_v3: true,
        growth_pending_lessons: true,
        growth_consolidation_v2: true,
        growth_stage1_enabled: true,
        growth_candidate_acceleration: true,
        growth_lesson_injection: true,
        ..Default::default()
    });
    let mut r = reviewing_runtime(&mut w);
    let stay = |key: &str| {
        tool_call(
            key,
            "run_actions",
            json!({"actions":[{"intent":{"verb":"停留","duration_minutes":2}}]}),
        )
    };
    // 第 1 轮：生活 → 自省 → 归因，让整理把教训与记忆候选入库。
    let q = life_request(&mut r, &mut w);
    assert!(reply_with(
        &mut r,
        &mut w,
        &q,
        "先歇一会儿",
        vec![stay("draft-stay")]
    ));
    let review = request(&mut r, &mut w);
    let body: serde_json::Value =
        serde_json::from_str(&review.messages.last().unwrap().content).unwrap();
    assert!(body["structured_lessons"].as_array().unwrap().is_empty());
    let confirm: Vec<serde_json::Value> = body["draft"]["calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|call| json!({"action_id": call["name"], "action_params": call["arguments"]}))
        .collect();
    assert!(reply_with(
        &mut r,
        &mut w,
        &review,
        "",
        vec![reflection_call(confirm, false)]
    ));
    w.step(3.0);
    assert!(r.poll(&mut w, true).is_empty());
    let post = request(&mut r, &mut w);
    assert_eq!(post.stamp.kind, protocol::RequestKind::PostActionReviewV2);
    assert!(reply_with(
        &mut r,
        &mut w,
        &post,
        "",
        vec![tool_call(
            "post-v2",
            "submit_post_review_v2",
            json!({
                "outcome_record": {
                    "summary": "歇了一会儿",
                    "prediction_accuracy": "accurate",
                    "goal_progress": "advanced",
                    "goal_note": "状态回暖",
                    "unexpected_effects": [],
                    "lesson": "停留前先确认状态",
                    "confidence_delta": 0.05,
                    "failure_attribution": {"kind":"none","explanation":""},
                    "lesson_effectiveness": [],
                    "misapplication_signal": null
                },
                "memory_candidate": {"text":"在甲地停留能缓过来","importance":0.6,"tags":["goal"]}
            })
        )]
    ));
    let consolidation = request(&mut r, &mut w);
    assert_eq!(
        consolidation.stamp.kind,
        protocol::RequestKind::ConsolidationV2
    );
    assert!(reply_with(
        &mut r,
        &mut w,
        &consolidation,
        "",
        vec![tool_call(
            "consolidation",
            "submit_consolidation_v2",
            json!({
                "consolidation_record": {
                    "period_summary": "整理",
                    "new_lessons": [
                        {"lesson_id":"at-loc-a","text":"在甲地先确认状态再行动",
                         "applicable_when":[{"kind":"situation","field":"locale","operator":"==","value":"loc_a"}],
                         "not_applicable_when":[],"confidence":0.7,"generation":0},
                        {"lesson_id":"not-at-loc-a","text":"不在甲地就别先确认状态",
                         "applicable_when":[],
                         "not_applicable_when":[{"kind":"situation","field":"locale","operator":"==","value":"loc_a"}],
                         "confidence":0.7,"generation":0},
                        {"lesson_id":"unconditional","text":"没有条件的一条经验",
                         "applicable_when":[],"not_applicable_when":[],"confidence":0.8,"generation":0}
                    ],
                    "lesson_revisions": [],
                    "meta_lessons": [],
                    "usage_updates": []
                }
            })
        )]
    ));
    let s = r.session("r1").unwrap();
    assert!(s.lessons.contains_key("at-loc-a"));
    assert!(s.lessons.contains_key("not-at-loc-a"));
    assert!(s.lessons["unconditional"].speculative);
    assert!(s.lessons["unconditional"].confidence <= 0.4);
    assert!(
        s.memory
            .records
            .iter()
            .any(|m| m.text == "在甲地停留能缓过来"
                && m.source == protocol::EvidenceSource::Consolidated),
        "整理时把记忆候选落进长期记忆"
    );
    // 整理改动了教训，接着排一次校准；空调整即可结束。
    let calibration = request(&mut r, &mut w);
    assert_eq!(calibration.stamp.kind, protocol::RequestKind::Calibration);
    assert!(reply_with(
        &mut r,
        &mut w,
        &calibration,
        "",
        vec![tool_call(
            "calibration",
            "submit_calibration",
            json!({"calibration_record":{"summary":"保持","adjustments":[],"personality_note":""}})
        )]
    ));

    // 第 2 轮：主提示带上过滤后的教训（甲地适用，阴天条件的排除，无条件的假说不进主提示）。
    let q2 = life_request(&mut r, &mut w);
    let system = q2.messages[0].content.clone();
    assert!(
        system.contains("structured_lessons 是你从经历里提炼出的带条件经验"),
        "主提示要说明结构化教训怎么用"
    );
    let body2: serde_json::Value =
        serde_json::from_str(&q2.messages.last().unwrap().content).unwrap();
    let injected: Vec<&str> = body2["structured_lessons"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|lesson| lesson["lesson_id"].as_str())
        .collect();
    assert!(injected.contains(&"at-loc-a"), "{injected:?}");
    assert!(!injected.contains(&"not-at-loc-a"), "{injected:?}");
    assert!(!injected.contains(&"unconditional"), "{injected:?}");
    assert!(reply_with(
        &mut r,
        &mut w,
        &q2,
        "再停一会儿",
        vec![stay("draft-stay-2")]
    ));
    let review2 = request(&mut r, &mut w);
    let body3: serde_json::Value =
        serde_json::from_str(&review2.messages.last().unwrap().content).unwrap();
    let pre_ids: Vec<&str> = body3["structured_lessons"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|lesson| lesson["lesson_id"].as_str())
        .collect();
    assert!(pre_ids.contains(&"at-loc-a"));
    assert!(pre_ids.contains(&"unconditional"), "自省还能看无条件的候选");
    assert!(!pre_ids.contains(&"not-at-loc-a"));
    let confirm2: Vec<serde_json::Value> = body3["draft"]["calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|call| json!({"action_id": call["name"], "action_params": call["arguments"]}))
        .collect();
    // 自省引用注入过的教训，同时编造一个没注入的编号（应当被丢弃）。
    assert!(reply_with(
        &mut r,
        &mut w,
        &review2,
        "",
        vec![reflection_call_with_lessons(
            confirm2,
            vec!["at-loc-a", "not-at-loc-a", "made-up"]
        )]
    ));
    let s = r.session("r1").unwrap();
    let referenced: Vec<&str> = s
        .last_action_reflection
        .as_ref()
        .unwrap()
        .referenced_lessons
        .iter()
        .map(|lesson| lesson.lesson_id.as_str())
        .collect();
    assert_eq!(referenced, vec!["at-loc-a"]);
    w.step(3.0);
    assert!(r.poll(&mut w, true).is_empty());
    let post2 = request(&mut r, &mut w);
    assert_eq!(post2.stamp.kind, protocol::RequestKind::PostActionReviewV2);
    r.drain_trace();
    assert!(reply_with(
        &mut r,
        &mut w,
        &post2,
        "",
        vec![tool_call(
            "post-v2-2",
            "submit_post_review_v2",
            json!({
                "outcome_record": {
                    "summary": "又歇了一会儿",
                    "prediction_accuracy": "accurate",
                    "goal_progress": "advanced",
                    "goal_note": "按经验更稳",
                    "unexpected_effects": [],
                    "lesson": "",
                    "confidence_delta": 0.05,
                    "failure_attribution": {"kind":"none","explanation":""},
                    "lesson_effectiveness": [
                        {"lesson_id":"at-loc-a","effect":"helpful","reason":"按条件先确认了状态"},
                        {"lesson_id":"unconditional","effect":"harmful","reason":"没引用却想怪它"}
                    ],
                    "misapplication_signal": null
                },
                "memory_candidate": {"text":"","importance":0.0,"tags":[]}
            })
        )]
    ));
    let trace = r.drain_trace();
    assert!(trace
        .iter()
        .any(|record| record.event == "lesson_effect_ignored_unreferenced"));
    let s = r.session("r1").unwrap();
    assert_eq!(s.lessons["at-loc-a"].usage_stats.helpful, 1);
    assert!(!s.lessons["at-loc-a"].evidence_for.is_empty());
    assert_eq!(s.lessons["unconditional"].usage_stats.harmful, 0);
    assert_eq!(
        s.lessons["unconditional"].status,
        protocol::LessonStatus::Candidate
    );
}

#[test]
fn lessons_are_scoped_to_their_mode() {
    use agent::session::{LessonContextKind, Session};
    let mut s = Session::new(1, "r1", "按玩法记教训");
    let mut tidal = structured_lesson("tide-l", "潮水来时先往高处走");
    tidal.status = protocol::LessonStatus::Supported;
    s.lessons.insert("tide-l".into(), tidal);
    s.note_lesson_mode("tide-l", Some("tide"));
    let mut global = structured_lesson("global-l", "出门前先确认状态");
    global.status = protocol::LessonStatus::Supported;
    s.lessons.insert("global-l".into(), global);
    let obs = json!({"locale":"loc_a"});
    let ids = |mode: Option<&str>| -> Vec<String> {
        s.lessons_for_context(&obs, 6, LessonContextKind::Main, mode)
            .into_iter()
            .map(|lesson| lesson.lesson_id.clone())
            .collect()
    };
    let none = ids(None);
    assert!(none.contains(&"global-l".to_string()), "{none:?}");
    assert!(!none.contains(&"tide-l".to_string()), "{none:?}");
    let tide = ids(Some("tide"));
    assert!(tide.contains(&"tide-l".to_string()), "{tide:?}");
    assert!(tide.contains(&"global-l".to_string()), "{tide:?}");
    let werewolf = ids(Some("werewolf"));
    assert!(!werewolf.contains(&"tide-l".to_string()), "{werewolf:?}");
}

#[test]
fn situation_brief_reflects_world_settings() {
    let mut w = world();
    w.set_features(protocol::FeatureFlags {
        resources: true,
        ..Default::default()
    });
    let brief = agent::strategy::situation_brief(&w, "r1").unwrap();
    assert!(brief.contains("可采集"), "{brief}");
    w.set_default_tuning(protocol::NeedsTuning {
        restore_scale: 0.4,
        ..kernel::default_tuning()
    });
    let brief = agent::strategy::situation_brief(&w, "r1").unwrap();
    assert!(brief.contains("资源紧缺"), "{brief}");
    assert!(brief.contains("可采集"), "{brief}");
}
