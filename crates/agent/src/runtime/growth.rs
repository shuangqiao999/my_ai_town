//! 成长回路：行动后评估（Post）与人格校准（Calibration）的请求组装。只读世界，不执行动作。
use super::{ResidentRuntime, Trace, RESERVE_MARGIN_PERCENT};
use crate::{
    context,
    conversation::{estimate_tokens, wire_bytes, Message, Role, ToolCall},
    growth, observation, prompts,
    session::Session,
};
use kernel::World;
use protocol::{ActionReflectionView, RequestKind};
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy)]
pub(super) struct NeedSnapshot {
    pub health: f64,
    pub water: f64,
    pub fullness: f64,
}

impl NeedSnapshot {
    pub(super) fn of(world: &World, actor: &str) -> Option<Self> {
        let actor = world.actor(actor)?;
        Some(Self {
            health: actor.needs.health.value,
            water: actor.needs.water.value,
            fullness: actor.needs.fullness.value,
        })
    }

    pub(super) fn survival_drop(self, after: Self) -> bool {
        self.health - after.health >= 5.0
            || self.water - after.water >= 10.0
            || self.fullness - after.fullness >= 10.0
    }
}

/// 等待动作/互动终态后做事后评估；只在内存里。
#[derive(Clone)]
pub(super) struct PendingPostReview {
    pub pre_view: ActionReflectionView,
    pub executed_calls: Vec<ToolCall>,
    pub revision: u64,
    pub seen_cursor: u64,
    pub sim_minutes: f64,
    /// 交谈发言本身会改变动作版本；回顾只检查通知与人身状态，不把它当成外部打断。
    pub chat: bool,
    pub needs_before: Option<NeedSnapshot>,
    pub survival_threats: Option<protocol::SurvivalThreatsView>,
    pub applicable_lessons: Vec<String>,
    /// 动作终态回执（{"ok":bool,...}）；begin_post_review 时回填，供事后归因与模型归因对账。
    pub receipt: Value,
}

impl ResidentRuntime {
    /// 动作/互动进入终态后，发起一次事后评估；额度不足或没有成长能力时跳过。
    pub(super) fn begin_post_review(
        &mut self,
        world: &World,
        s: &mut Session,
        pending: &PendingPostReview,
        result: Value,
    ) {
        if !world.features().growth || !s.action_reflection || s.in_flight.is_some() {
            return;
        }
        // 回填动作终态回执，供事后归因与模型归因对账；clone 一份，result 还要进请求体。
        if let Some(stored) = self.pending_post_reviews.get_mut(&s.actor_id) {
            stored.receipt = result.clone();
        }
        let (raw, _) = match observation::observe(world, &s.actor_id, s.cursors.acknowledged) {
            Ok(value) => value,
            Err(_) => return,
        };
        let (observation, _) = context::view::observation(s, &raw, 16_000);
        let v2 = world.features().growth_post_review_v2;
        let mut body = json!({
            "task": if v2 {
                "行动后归因：输出 JSON 评估结果、失败归因、教训效果和误用信号，不执行新动作。"
            } else {
                "行动后对照：输出 JSON 评估结果，不执行新动作。"
            },
            "time": world.clock(),
            "character": s.instructions,
            "pre_reflection": {
                "internal_thought": pending.pre_view.internal_thought,
                "self_question": pending.pre_view.self_question,
                "predicted_outcome": pending.pre_view.predicted_outcome,
                "goal_alignment": pending.pre_view.goal_alignment,
                "risk": pending.pre_view.risk,
                "confidence": pending.pre_view.confidence,
                "reason": pending.pre_view.reason,
                "referenced_lessons": pending.pre_view.referenced_lessons,
                "lesson_applicability": pending.pre_view.lesson_applicability,
                "lesson_usage_plan": pending.pre_view.lesson_usage_plan
            },
            "executed_calls": pending
                .executed_calls
                .iter()
                .map(|c| json!({"name": c.name, "arguments": c.arguments}))
                .collect::<Vec<_>>(),
            "execution_result": result,
            "observation_after": observation,
            "goals": context::view::goals(s)
        });
        if v2 {
            let lessons = {
                let referenced: std::collections::BTreeSet<&str> = pending
                    .pre_view
                    .referenced_lessons
                    .iter()
                    .map(|lesson| lesson.lesson_id.as_str())
                    .collect();
                let mut lessons: Vec<&protocol::LessonView> =
                    pending.pre_view.referenced_lessons.iter().collect();
                for lesson in s.lessons_for_context(
                    &observation,
                    12,
                    crate::session::LessonContextKind::PreReflection,
                    world.game_mode(),
                ) {
                    if !referenced.contains(lesson.lesson_id.as_str()) {
                        lessons.push(lesson);
                    }
                }
                lessons
            };
            body["structured_lessons"] = json!(lessons);
            // 本轮真正注入主循环的教训；模型行动时看到的是这些，事后评估据此优先归因。
            // 交谈回顾不涉及主循环注入，跳过，避免带上上一轮生活决策的旧注入。
            if !pending.chat {
                let main_injected: Vec<&protocol::LessonView> = s
                    .injected_lesson_ids
                    .iter()
                    .filter_map(|id| s.lessons.get(id))
                    .collect();
                body["main_injected_lessons"] = json!(main_injected);
            }
            self.queue_growth_request(
                world,
                s,
                RequestKind::PostActionReviewV2,
                prompts::post_review_v2_system(),
                body,
                vec![growth::post_v2_tool()],
            );
            return;
        }
        self.queue_growth_request(
            world,
            s,
            RequestKind::PostActionReview,
            prompts::post_review_system(),
            body,
            vec![growth::post_tool()],
        );
    }

    pub(super) fn begin_meta_learning(
        &mut self,
        world: &World,
        s: &mut Session,
        lesson_id: &str,
        signal: &protocol::MisapplicationSignalView,
        outcome_id: &str,
    ) -> bool {
        if !world.features().growth_meta_learning
            || !world.features().growth_post_review_v2
            || !s.action_reflection
            || s.in_flight.is_some()
            || (world.features().growth_meta_guard
                && s.behavior.lifetime_successful_outcomes
                    < self.behavior_rules.meta_learning_min_outcomes)
        {
            return false;
        }
        let Some(lesson) = s.lessons.get(lesson_id) else {
            return false;
        };
        if lesson.origin == protocol::LessonOrigin::Meta {
            self.record(
                world,
                s,
                Trace::new(
                    "meta_learning_recursion_blocked",
                    json!({"lesson_id": lesson_id}),
                ),
            );
            return false;
        }
        let body = json!({
            "task": "教训误用诊断：输出 JSON 修正，不执行动作。",
            "time": world.clock(),
            "character": s.instructions,
            "original_lesson": lesson,
            "misapplication_signal": signal,
            "outcome_id": outcome_id,
            "recent_outcomes": s.outcome_records.iter().rev().take(6).collect::<Vec<_>>(),
            "structured_lessons": s.active_lessons(12),
            "lesson_unapplied": s.unapplied_lesson_summary(
                6,
                self.growth_rules.unapplied_signal_meta_min_count,
            ),
            "self_model": s.self_model,
            "personality": s.personality
        });
        self.queue_growth_request(
            world,
            s,
            RequestKind::MetaLearningReview,
            prompts::meta_learning_system(),
            body,
            vec![growth::meta_learning_tool()],
        )
    }

    pub(super) fn begin_consolidation_v2(&mut self, world: &World, s: &mut Session) -> bool {
        if !world.features().growth_consolidation_v2
            || !s.action_reflection
            || s.in_flight.is_some()
        {
            return false;
        }
        s.consolidation_repair_done = false;
        if world.features().growth_stage1_enabled && world.features().growth_candidate_acceleration
        {
            let promoted = s.promote_matured_candidates(
                world.minutes(),
                self.growth_rules.candidate_acceleration_minutes,
            );
            if promoted > 0 {
                self.record(
                    world,
                    s,
                    Trace::new("candidate_matured", json!({"count": promoted})),
                );
            }
        }
        let body = consolidation_body(world, s, &self.growth_rules);
        self.queue_growth_request(
            world,
            s,
            RequestKind::ConsolidationV2,
            prompts::consolidation_v2_system(),
            body,
            vec![growth::consolidation_v2_tool()],
        )
    }

    /// 第一次整理结果无法解析时，再给模型一次带具体错误和旧输出的修复机会。
    pub(super) fn begin_consolidation_repair(
        &mut self,
        world: &World,
        s: &mut Session,
        error: &str,
        preview: &str,
    ) -> bool {
        if !world.features().growth_consolidation_v2
            || !s.action_reflection
            || s.in_flight.is_some()
        {
            return false;
        }
        let mut body = consolidation_body(world, s, &self.growth_rules);
        body["repair"] = json!({
            "instruction": "上一次整理结果不是合法完整的 consolidation_record。只输出一个合法的 submit_consolidation_v2 JSON；必须包含 period_summary、new_lessons、lesson_revisions、meta_lessons、usage_updates。不要输出旧字段 lessons。",
            "error": error.chars().take(600).collect::<String>(),
            "previous_reply": preview.chars().take(2400).collect::<String>()
        });
        self.queue_growth_request(
            world,
            s,
            RequestKind::ConsolidationV2,
            prompts::consolidation_v2_system(),
            body,
            vec![growth::consolidation_v2_tool()],
        )
    }

    pub(super) fn begin_lesson_lifecycle(&mut self, world: &World, s: &mut Session) -> bool {
        if !world.features().growth_lesson_lifecycle
            || !s.action_reflection
            || s.in_flight.is_some()
        {
            return false;
        }
        let body = json!({
            "task": "教训生命周期审计：输出 JSON 状态转换，不执行动作。",
            "time": world.clock(),
            "character": s.instructions,
            "periods_since_last_audit": s.lifecycle_periods,
            "last_lifecycle_run_at": s.last_lifecycle_run_at,
            "structured_lessons": s.active_lessons(24),
            "all_lessons": s.lessons.values().collect::<Vec<_>>(),
            "meta_unstable_flags": s.meta_unstable_flags,
            "recent_lifecycle_records": s.lifecycle_records.iter().rev().take(3).collect::<Vec<_>>(),
            "recent_outcomes": s.outcome_records.iter().rev().take(8).collect::<Vec<_>>(),
            "self_model": s.self_model
        });
        self.queue_growth_request(
            world,
            s,
            RequestKind::LessonLifecycle,
            prompts::lesson_lifecycle_system(),
            body,
            vec![growth::lesson_lifecycle_tool()],
        )
    }

    /// 周期整理成功后发起一次人格校准；额度不足或没有成长能力时跳过。
    pub(super) fn begin_calibration(&mut self, world: &World, s: &mut Session) -> bool {
        if !world.features().growth || !s.action_reflection || s.in_flight.is_some() {
            return false;
        }
        let body = json!({
            "task": "人格校准：输出 JSON 校准结果，不执行动作。",
            "time": world.clock(),
            "character": s.instructions,
            "personality": s.personality,
            "self_model": s.self_model,
            "outcome_records": s.outcome_records,
            "latest_consolidation": s.consolidation_records.last(),
            "lesson_unapplied": s.unapplied_lesson_summary(
                8,
                self.growth_rules.unapplied_signal_min_count,
            ),
            "pending_goal_adjustment": s.pending_goal_adjustment
        });
        self.queue_growth_request(
            world,
            s,
            RequestKind::Calibration,
            prompts::calibration_system(),
            body,
            vec![growth::calibration_tool()],
        )
    }

    pub(super) fn queue_growth_request(
        &mut self,
        world: &World,
        s: &mut Session,
        kind: RequestKind,
        system: String,
        body: Value,
        tools: Vec<Value>,
    ) -> bool {
        let request_id = s.last_request_id;
        let tools_json = serde_json::to_string(&tools).expect("工具定义可序列化");
        let mut system = system;
        let world_rules = prompts::world_rules_block(&s.worldview, s.world_behavior);
        if !world_rules.is_empty() {
            system.push_str("\n\n");
            system.push_str(&world_rules);
        }
        let messages = vec![
            Message::text(Role::System, system),
            Message::text(Role::User, body.to_string()),
        ];
        let sent_bytes = wire_bytes(&messages) + tools_json.len() as u64;
        let estimated = estimate_tokens(sent_bytes, self.state.bytes_per_token);
        let max_output_tokens = self.state.limits.max_output_tokens;
        let reserve = estimated + estimated * RESERVE_MARGIN_PERCENT / 100 + max_output_tokens;
        if self.check_budget(s, reserve).is_err() {
            self.record(
                world,
                s,
                Trace::new(
                    "growth_skipped",
                    json!({"kind": kind, "reason": "额度不足"}),
                )
                .request(request_id),
            );
            return false;
        }
        self.state.next_request += 1;
        let stamp = crate::session::RequestStamp {
            id: self.state.next_request,
            epoch: self.state.epoch,
            revision: world.actor(&s.actor_id).map_or(0, |a| a.actions.revision),
            seen_cursor: world.actor(&s.actor_id).map_or(0, |a| a.journal.cursor()),
            sim_minutes: world.minutes(),
            reserved_tokens: reserve,
            day: kernel::calendar::day_index(world.minutes()),
            sent_bytes,
            prefix_digest: 0,
            kind,
        };
        s.daily.charge(reserve);
        self.state.lifetime.charge(reserve);
        self.ledger_open(s, &stamp, kind, estimated);
        s.in_flight = Some(stamp.clone());
        s.last_request_id = stamp.id;
        let request = super::AgentRequest {
            actor_id: s.actor_id.clone(),
            session_id: s.id,
            stamp,
            messages,
            tools,
            max_output_tokens,
            survival_assessment: false,
        };
        self.record(
            world,
            s,
            Trace::new("growth_request", json!({"request": request, "kind": kind}))
                .request(request.stamp.id),
        );
        self.queued_growth_requests.push(request);
        true
    }

    pub(super) fn store_pending_post_review(&mut self, actor: &str, pending: PendingPostReview) {
        self.pending_post_reviews.insert(actor.into(), pending);
    }

    pub(super) fn take_pending_post_review(&mut self, actor: &str) -> Option<PendingPostReview> {
        self.pending_post_reviews.remove(actor)
    }

    pub(super) fn pending_post_review(&self, actor: &str) -> Option<&PendingPostReview> {
        self.pending_post_reviews.get(actor)
    }
}

fn consolidation_body(world: &World, s: &Session, rules: &growth::GrowthRules) -> Value {
    let latest_v2 = s
        .consolidation_records
        .iter()
        .rev()
        .find(|record| is_v2_consolidation(record))
        .map(|record| {
            json!({
                "clock": record.clock,
                "period_summary": record.period_summary,
                "new_lessons": record.new_lessons,
                "lesson_revisions": record.lesson_revisions,
                "meta_lessons": record.meta_lessons,
                "usage_updates": record.usage_updates
            })
        });
    let latest_legacy = s
        .consolidation_records
        .iter()
        .rev()
        .find(|record| !is_v2_consolidation(record))
        .map(|record| record.period_summary.clone());
    json!({
        "task": "结构化教训整理：输出 JSON，不执行动作。",
        "time": world.clock(),
        "character": s.instructions,
        "latest_v2_consolidation": latest_v2,
        "legacy_notebook_summary": latest_legacy,
        "pending_lessons": s.pending_lessons,
        "pending_revisions": s.pending_revisions,
        "pending_meta_lessons": s.pending_meta_lessons,
        "structured_lessons": s.active_lessons(20),
        "lesson_unapplied": s.unapplied_lesson_summary(8, rules.unapplied_signal_min_count),
        "memory_candidates": s.memory_candidates,
        "recent_outcomes": s.outcome_records.iter().rev().take(8).collect::<Vec<_>>(),
        "self_model": s.self_model,
        "personality": s.personality
    })
}

fn is_v2_consolidation(record: &protocol::ConsolidationRecordView) -> bool {
    !record.new_lessons.is_empty()
        || !record.lesson_revisions.is_empty()
        || !record.meta_lessons.is_empty()
        || !record.usage_updates.is_empty()
        || !record.revision_history.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(health: f64, water: f64, fullness: f64) -> NeedSnapshot {
        NeedSnapshot {
            health,
            water,
            fullness,
        }
    }

    #[test]
    fn survival_drop_needs_health_five_or_water_food_ten() {
        let before = snapshot(100.0, 100.0, 100.0);
        assert!(before.survival_drop(snapshot(95.0, 100.0, 100.0)));
        assert!(before.survival_drop(snapshot(100.0, 90.0, 100.0)));
        assert!(before.survival_drop(snapshot(100.0, 100.0, 90.0)));
        assert!(!before.survival_drop(snapshot(95.1, 90.1, 90.1)));
    }
}
