//! 模型回复的处理：结算用量、退回过时回复、执行工具、结束一轮。
//! 待完成工具的结算在 pending.rs，想法记录规则在 thought.rs。
use super::{
    event_arrived, pending::ToolResult, retry, thought::note_thought, RequestKind, RequestStatus,
    ResidentRuntime, Trace, BYTES_PER_TOKEN_RANGE, BYTES_PER_TOKEN_SMOOTHING,
};
use crate::{
    conversation::{Message, ModelError, ModelReply, Role, ToolCall, Usage},
    notebook::REFLECTION_INTERVAL,
    observation, prompts,
    session::{KnownPrefix, RequestStamp, Session},
    tools::{self, ToolContext, ToolError, ToolErrorKind, ToolName, ToolOutcome},
};
use kernel::World;
use protocol::InteractionCommand;
use serde_json::{json, Value};

/// 整理轮次里回看阅读内容的来回上限；超过就结束这一批，下次再整理。
const READING_DIALOGUE_MAX: usize = 12;
/// 一次醒来里，生活轮次只有想法没有动作时最多提醒几次；再多就按原来的等待处理。
const NO_ACTION_NUDGES: u32 = 2;

/// host 交回的一次模型回复。
struct ReplyEnvelope {
    actor: String,
    id: u64,
    epoch: u64,
    reply: Result<ModelReply, ModelError>,
    latency_ms: u64,
}

/// 回复对应的那次请求；处理过程中各步共用。
pub(super) struct RepliedRound {
    pub(super) id: u64,
    pub(super) stamp: RequestStamp,
    pub(super) kind: RequestKind,
    /// 发出请求时会话已有的消息数；精确前缀按这个数计。
    sent_messages: usize,
    usage: Option<Usage>,
}
impl RepliedRound {
    pub(super) fn reflecting(&self) -> bool {
        self.kind == RequestKind::Reflection
    }
    /// 生活会话只增不改：这次的 prompt 就是下次请求前缀的精确计数。
    fn known(&self, messages: usize, tokens: u64) -> Option<KnownPrefix> {
        (self.kind == RequestKind::Life && self.usage.is_some()).then_some(KnownPrefix {
            prefix_digest: self.stamp.prefix_digest,
            messages,
            tokens,
        })
    }
}

/// 执行完一轮工具调用的结论。
struct CallsOutcome {
    /// 有调用因请求期间的重要通知被退回。
    outdated: bool,
    /// 工具名列表，写进台账。
    names: String,
}

#[derive(Clone, Copy)]
pub(super) enum OutdatedCause {
    Revision,
    Notice,
}
impl OutdatedCause {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Revision => "revision",
            Self::Notice => "notice",
        }
    }
}

impl ResidentRuntime {
    /// host 的调用入口，参数与 `ReplyEnvelope` 一一对应。返回是否采纳了这次回复。
    pub fn on_reply(
        &mut self,
        world: &mut World,
        actor: &str,
        id: u64,
        epoch: u64,
        reply: Result<ModelReply, ModelError>,
        latency_ms: u64,
    ) -> bool {
        self.receive(
            world,
            ReplyEnvelope {
                actor: actor.into(),
                id,
                epoch,
                reply,
                latency_ms,
            },
        )
    }

    fn receive(&mut self, world: &mut World, envelope: ReplyEnvelope) -> bool {
        let Some(mut s) = self.state.sessions.remove(&envelope.actor) else {
            return false;
        };
        let adopted = self.settle_reply(world, &mut s, envelope);
        self.state.sessions.insert(s.actor_id.clone(), s);
        adopted
    }

    fn settle_reply(&mut self, world: &mut World, s: &mut Session, env: ReplyEnvelope) -> bool {
        let matching = s.in_flight.as_ref().is_some_and(|f| {
            f.id == env.id && f.epoch == env.epoch && env.epoch == self.state.epoch
        });
        if !matching {
            let trace = Trace::new("stale_reply", json!({"epoch":env.epoch})).request(env.id);
            self.record(world, s, trace);
            return false;
        }
        let stamp = s.in_flight.take().expect("刚检查过在途请求");
        let round = RepliedRound {
            id: env.id,
            kind: stamp.kind,
            stamp,
            sent_messages: s.messages.len(),
            usage: env.reply.as_ref().ok().and_then(|r| r.usage),
        };
        self.settle_usage(world, s, &round, &env);
        // 记下产出本条回复的模型，供学习信号按模型区分可信度。
        if let Some(model) = env.reply.as_ref().ok().and_then(|r| r.model.clone()) {
            s.last_model = Some(model);
        }
        if round.kind == RequestKind::AutopilotThought {
            self.settle_autopilot_thought(world, s, &round, env.reply);
            return true;
        }
        if round.kind == RequestKind::ActionReflection {
            self.settle_action_reflection(world, s, &round, env.reply);
            return true;
        }
        if round.kind == RequestKind::PostActionReview {
            self.settle_post_review(world, s, &round, env.reply);
            return true;
        }
        if round.kind == RequestKind::PostActionReviewV2 {
            self.settle_post_review_v2(world, s, &round, env.reply);
            return true;
        }
        if round.kind == RequestKind::MetaLearningReview {
            self.settle_meta_learning(world, s, &round, env.reply);
            return true;
        }
        if round.kind == RequestKind::ConsolidationV2 {
            self.settle_consolidation_v2(world, s, &round, env.reply);
            return true;
        }
        if round.kind == RequestKind::LessonLifecycle {
            self.settle_lesson_lifecycle(world, s, &round, env.reply);
            return true;
        }
        if round.kind == RequestKind::Calibration {
            self.settle_calibration(world, s, &round, env.reply);
            return true;
        }
        if self.reject_outdated(world, s, &round) {
            return false;
        }
        match env.reply.and_then(|r| {
            r.validate()?;
            Ok(r)
        }) {
            Err(error) => self.handle_model_error(world, s, &round, error),
            Ok(reply) => self.adopt_reply(world, s, &round, reply),
        }
        if round.reflecting() {
            self.finish_reflection_round(world, s, &round);
        }
        true
    }

    /// 用真实计量替换预留值、校准字节系数，并把回复写进台账与轨迹。
    fn settle_usage(
        &mut self,
        world: &World,
        s: &mut Session,
        round: &RepliedRound,
        env: &ReplyEnvelope,
    ) {
        let stamp = &round.stamp;
        if let Some(usage) = &round.usage {
            self.state.lifetime.reconcile(stamp.reserved_tokens, usage);
            if s.daily.day == stamp.day {
                s.daily.reconcile(stamp.reserved_tokens, usage);
            }
            if usage.input_tokens > 0 && stamp.sent_bytes > 0 {
                let ratio = stamp.sent_bytes as f64 / usage.input_tokens as f64;
                let smoothed = (1.0 - BYTES_PER_TOKEN_SMOOTHING) * self.state.bytes_per_token
                    + BYTES_PER_TOKEN_SMOOTHING * ratio;
                self.state.bytes_per_token =
                    smoothed.clamp(*BYTES_PER_TOKEN_RANGE.start(), *BYTES_PER_TOKEN_RANGE.end());
            }
        }
        self.ledger_reply(round.id, env.latency_ms, round.usage.as_ref());
        let data = json!({
            "reply": env.reply,
            "latency_ms": env.latency_ms,
            "observed_at": stamp.sim_minutes,
            "adopted_at": world.minutes(),
            "sim_delay": world.minutes() - stamp.sim_minutes,
            "reserved_tokens": stamp.reserved_tokens,
            "usage": round.usage,
            "actual_tokens": round.usage.map(|u| u.total()),
            "sent_bytes": stamp.sent_bytes,
            "bytes_per_token": self.state.bytes_per_token
        });
        self.record(world, s, Trace::new("response", data).request(round.id));
    }

    /// 自省回复：确认或修正后执行；世界已变化、结果非法或模型失败时按安全规则回退。
    fn settle_action_reflection(
        &mut self,
        world: &mut World,
        s: &mut Session,
        round: &RepliedRound,
        reply: Result<ModelReply, ModelError>,
    ) {
        let Some(pending) = self.take_action_reflection(&s.actor_id) else {
            self.ledger_close(round.id, RequestStatus::Failed, "缺少待反思草案");
            self.record(
                world,
                s,
                Trace::new("action_reflection_missing", json!({})).request(round.id),
            );
            return;
        };
        let reply = reply.and_then(|reply| {
            reply.validate()?;
            Ok(reply)
        });
        let personality = s.personality;
        let allow_gate_retry =
            s.streaks.reflection_retries < self.behavior_rules.max_reflection_retries_per_wake;
        let resolution = self.resolve_action_reflection(
            world,
            &s.actor_id,
            &pending,
            reply,
            world.minutes(),
            round.id,
            personality,
            allow_gate_retry,
        );
        let (accepted, view, calls, thought, check_stamp, block_reason) = match resolution {
            super::action_reflection::Resolution::Accepted {
                view,
                calls,
                thought,
            } => (true, Some(view), calls, thought, round.stamp.clone(), None),
            super::action_reflection::Resolution::Fallback {
                view,
                calls,
                thought,
            } => (
                false,
                view,
                calls,
                thought,
                pending.original_stamp.clone(),
                None,
            ),
            super::action_reflection::Resolution::RetrySurvival => {
                let chat = pending.kind == RequestKind::Chat;
                let requeued = self.begin_action_reflection_with(
                    world,
                    s,
                    &pending.original_stamp,
                    round.id,
                    &pending.draft,
                    chat,
                    true,
                    false,
                );
                self.ledger_close(
                    round.id,
                    RequestStatus::FormatRetry,
                    "忽略了 severe 生存威胁，追加一次评估",
                );
                self.record(
                    world,
                    s,
                    Trace::new("survival_threat_retry", json!({"requeued": requeued}))
                        .request(round.id),
                );
                if requeued {
                    s.streaks.reflection_retries = s.streaks.reflection_retries.saturating_add(1);
                    return;
                }
                (
                    false,
                    None,
                    pending.draft.calls.clone(),
                    pending.draft.thought.clone(),
                    pending.original_stamp.clone(),
                    None,
                )
            }
            super::action_reflection::Resolution::RetryEnvironment => {
                let chat = pending.kind == RequestKind::Chat;
                let requeued = self.begin_action_reflection_with(
                    world,
                    s,
                    &pending.original_stamp,
                    round.id,
                    &pending.draft,
                    chat,
                    false,
                    true,
                );
                self.ledger_close(
                    round.id,
                    RequestStatus::FormatRetry,
                    "环境风险未显式评估，追加一次复评",
                );
                self.record(
                    world,
                    s,
                    Trace::new("environment_risk_retry", json!({"requeued": requeued}))
                        .request(round.id),
                );
                if requeued {
                    s.streaks.reflection_retries = s.streaks.reflection_retries.saturating_add(1);
                    return;
                }
                (
                    false,
                    None,
                    vec![ToolCall {
                        id: format!("ar{}_blocked_wait", round.id),
                        name: "wait_for".into(),
                        arguments: json!({
                            "minutes": 10,
                            "reason": "环境风险复评未能发出，暂缓行动"
                        }),
                    }],
                    pending.draft.thought.clone(),
                    pending.original_stamp.clone(),
                    Some("environment_risk_blocked"),
                )
            }
            super::action_reflection::Resolution::Blocked {
                view,
                calls,
                thought,
                reason,
            } => {
                self.record(
                    world,
                    s,
                    Trace::new(
                        reason,
                        json!({
                            "calls": calls.iter().map(|call| call.name.clone()).collect::<Vec<_>>()
                        }),
                    )
                    .request(round.id),
                );
                (
                    false,
                    Some(view),
                    calls,
                    thought,
                    round.stamp.clone(),
                    Some(reason),
                )
            }
        };
        if world.features().survival_threats_pre_assessment {
            let severe = pending
                .survival_threats
                .as_ref()
                .is_some_and(|block| block.has_threat(protocol::SurvivalThreatSeverity::Severe));
            if pending.survival_retried
                && super::action_reflection::severe_ignored(
                    pending.survival_threats.as_ref(),
                    view.as_ref()
                        .and_then(|view| view.survival_threat_assessment.as_ref()),
                )
            {
                self.record(
                    world,
                    s,
                    Trace::new("survival_threat_ignored", json!({"retried": true}))
                        .request(round.id),
                );
            }
            if let Some(assessment) = view
                .as_ref()
                .and_then(|view| view.survival_threat_assessment.as_ref())
            {
                if severe
                    && assessment.overall_decision == protocol::SurvivalDecision::DeferSurvival
                {
                    self.record(
                        world,
                        s,
                        Trace::new(
                            "survival_deferred_with_severe",
                            json!({"justification": assessment.justification}),
                        )
                        .request(round.id),
                    );
                }
                if assessment.overall_decision == protocol::SurvivalDecision::HandleSurvival
                    && !super::action_reflection::calls_handle_threats(
                        calls.as_slice(),
                        pending.survival_threats.as_ref(),
                    )
                {
                    self.record(
                        world,
                        s,
                        Trace::new(
                            "survival_claimed_not_handled",
                            json!({"calls": calls.len()}),
                        )
                        .request(round.id),
                    );
                }
            }
        }
        let chat = pending.kind == RequestKind::Chat;
        if !still_current(world, &s.actor_id, &check_stamp)
            || (chat && !world.chat_turn(&s.actor_id))
        {
            let cause = world
                .actor(&s.actor_id)
                .filter(|a| a.actions.revision != check_stamp.revision)
                .map_or(OutdatedCause::Notice, |_| OutdatedCause::Revision);
            s.restart_wake_count();
            if chat {
                s.chat.pending = None;
            } else {
                s.messages
                    .push(Message::text(Role::User, prompts::OUTDATED_BY_REVISION));
            }
            self.note_outdated(world, s, round, cause);
            self.ledger_close(
                round.id,
                RequestStatus::Outdated,
                "世界变化，自省后的草案未执行",
            );
            self.record(
                world,
                s,
                Trace::new(
                    "action_reflection_discarded",
                    json!({"cause":cause.as_str(),"accepted":accepted,"chat":chat}),
                )
                .request(round.id),
            );
            return;
        }
        if let Some(view) = view.as_ref() {
            if accepted && pending.environment_retried {
                self.record(
                    world,
                    s,
                    Trace::new(
                        "environment_risk_accepted",
                        json!({"risk": view.risk, "risk_note": view.risk_note}),
                    )
                    .request(round.id),
                );
            }
            if world.features().growth_pre_reflection_v3 {
                let ids: Vec<String> = view
                    .referenced_lessons
                    .iter()
                    .map(|lesson| lesson.lesson_id.clone())
                    .collect();
                s.note_lesson_reference(&ids, world.minutes());
            }
            if world.features().growth_stage1_enabled
                && world.features().growth_candidate_acceleration
            {
                s.record_lesson_usage_feedback(view, world.minutes(), round.id);
            }
            s.last_action_reflection = Some(view.clone());
            let note = view.memory_note.trim();
            if !note.is_empty()
                && !matches!(
                    crate::worldview::WorldviewGuard {
                        anchors: s.worldview_anchors.clone()
                    }
                    .assess(note),
                    crate::worldview::GuardOutcome::Reject(_)
                )
            {
                s.push_memory_candidate(crate::session::MemoryCandidate {
                    at: world.minutes(),
                    text: note.into(),
                    importance: 0.45,
                    tags: vec!["reflection".into(), "pre_action".into()],
                });
            }
        }
        s.streaks.model_failures = 0;
        s.input.rejections = 0;
        s.cursors.acknowledged = s.cursors.acknowledged.max(check_stamp.seen_cursor);
        let assistant = Message {
            role: Role::Assistant,
            content: thought.clone(),
            calls: calls.clone(),
            call_id: None,
        };
        let final_reply = ModelReply {
            thought: thought.clone(),
            calls: calls.clone(),
            usage: None,
            model: None,
        };
        let reviewable = calls.iter().any(|c| {
            matches!(
                c.name.as_str(),
                "run_actions"
                    | "interact"
                    | "offer_invitation"
                    | "reply_invitation"
                    | "mode_action"
            )
        });
        if chat {
            s.chat.commit();
            s.chat.messages.push(assistant);
            if !thought.trim().is_empty() {
                note_thought(world, &s.actor_id, RequestKind::Chat, &final_reply);
            }
            let exec_round = RepliedRound {
                id: round.id,
                stamp: round.stamp.clone(),
                kind: RequestKind::Chat,
                sent_messages: s.chat.messages.len(),
                usage: round.usage,
            };
            let outcome = self.execute_calls(world, s, &exec_round, calls.clone());
            let result = last_chat_tool_result(s);
            let status = if outcome.outdated {
                RequestStatus::Outdated
            } else {
                RequestStatus::Adopted
            };
            self.ledger_close(
                round.id,
                status,
                if accepted {
                    format!("发言前自省采纳：{}", outcome.names)
                } else if let Some(reason) = block_reason {
                    format!(
                        "{}：{}",
                        if reason == "caution_blocked" {
                            "高风险草案复核未通过，改为暂缓"
                        } else {
                            "环境风险复核未通过，改为保守动作"
                        },
                        outcome.names
                    )
                } else {
                    format!("自省未采纳，按原草案发言：{}", outcome.names)
                },
            );
            self.finish_chat_round(world, s, &exec_round, outcome.outdated);
            if reviewable {
                if let Some(view) = view {
                    let pending = super::growth::PendingPostReview {
                        pre_view: view,
                        executed_calls: calls,
                        revision: check_stamp.revision,
                        seen_cursor: check_stamp.seen_cursor,
                        sim_minutes: world.minutes(),
                        chat: true,
                        needs_before: pending.needs_before,
                        survival_threats: pending.survival_threats.clone(),
                        applicable_lessons: pending.applicable_lessons.clone(),
                        receipt: Value::Null,
                    };
                    self.store_pending_post_review(&s.actor_id, pending.clone());
                    self.begin_post_review(world, s, &pending, result);
                }
            }
            self.record(
                world,
                s,
                Trace::new(
                    "chat_action_reflection",
                    json!({"accepted":accepted,"calls":outcome.names}),
                )
                .request(round.id),
            );
            return;
        }
        s.messages.push(assistant);
        if !thought.trim().is_empty() {
            note_thought(world, &s.actor_id, RequestKind::Life, &final_reply);
        }
        let exec_round = RepliedRound {
            id: round.id,
            stamp: round.stamp.clone(),
            kind: RequestKind::Life,
            sent_messages: s.messages.len(),
            usage: round.usage,
        };
        let outcome = self.execute_calls(world, s, &exec_round, calls.clone());
        if reviewable {
            if let Some(view) = view {
                self.store_pending_post_review(
                    &s.actor_id,
                    super::growth::PendingPostReview {
                        pre_view: view,
                        executed_calls: calls,
                        revision: check_stamp.revision,
                        seen_cursor: check_stamp.seen_cursor,
                        sim_minutes: world.minutes(),
                        chat: false,
                        needs_before: pending.needs_before,
                        survival_threats: pending.survival_threats.clone(),
                        applicable_lessons: pending.applicable_lessons.clone(),
                        receipt: Value::Null,
                    },
                );
            }
        }
        let status = if outcome.outdated {
            RequestStatus::Outdated
        } else {
            RequestStatus::Adopted
        };
        let detail = if accepted {
            format!("行动前自省采纳：{}", outcome.names)
        } else if let Some(reason) = block_reason {
            format!(
                "{}：{}",
                if reason == "caution_blocked" {
                    "高风险草案复核未通过，改为暂缓"
                } else {
                    "环境风险复核未通过，改为保守动作"
                },
                outcome.names
            )
        } else {
            format!("自省未采纳，执行原草案：{}", outcome.names)
        };
        self.ledger_close(round.id, status, detail);
        self.finish_life_round(world, s, &exec_round, outcome.outdated);
        self.record(
            world,
            s,
            Trace::new(
                "action_reflection",
                json!({"accepted":accepted,"calls":outcome.names}),
            )
            .request(round.id),
        );
    }

    /// 行动后评估：只写角色卡与候选记忆，不执行世界动作。
    fn settle_post_review(
        &mut self,
        world: &mut World,
        s: &mut Session,
        round: &RepliedRound,
        reply: Result<ModelReply, ModelError>,
    ) {
        let Some(pending) = self.take_pending_post_review(&s.actor_id) else {
            self.ledger_close(round.id, RequestStatus::Failed, "缺少待评估的动作");
            return;
        };
        let current = if pending.chat {
            world.actor(&s.actor_id).is_some_and(|a| {
                a.actions.agent_controlled
                    && !a.needs.incapacitated()
                    && !event_arrived(a, pending.seen_cursor, None)
            })
        } else {
            still_current(world, &s.actor_id, &pending_review_stamp(&pending))
        };
        if !current {
            self.ledger_close(round.id, RequestStatus::Outdated, "世界变化，跳过事后评估");
            return;
        }
        let reply = reply.and_then(|reply| {
            reply.validate()?;
            Ok(reply)
        });
        let arguments = single_growth_call(&reply, crate::growth::POST_TOOL);
        let parsed = arguments
            .as_ref()
            .and_then(|v| serde_json::to_string(v).ok())
            .and_then(|text| crate::growth::PostActionReviewReply::parse(&text).ok())
            .filter(|p| p.validate().is_ok());
        let Some(parsed) = parsed else {
            self.ledger_close(round.id, RequestStatus::Failed, "事后评估结果无效");
            return;
        };
        let at = world.minutes();
        let outcome = parsed.outcome_view(at);
        s.push_outcome(outcome.clone());
        self.note_unapplied_lessons(world, s, round, &pending, &outcome);
        if world.features().growth_pending_lessons
            && !parsed.outcome_record.lesson.trim().is_empty()
        {
            s.add_pending_lesson(
                &parsed.outcome_record.lesson,
                &format!("outcome:{}", kernel::clock_string(at)),
                at,
            );
            if world.features().growth_consolidation_v2 {
                s.needs_consolidation_v2 = true;
            }
        }
        let guard = crate::worldview::WorldviewGuard {
            anchors: s.worldview_anchors.clone(),
        };
        if parsed.memory_candidate.importance >= 0.3
            && !parsed.memory_candidate.text.trim().is_empty()
            && !matches!(
                guard.assess(&parsed.memory_candidate.text),
                crate::worldview::GuardOutcome::Reject(_)
            )
        {
            s.push_memory_candidate(crate::session::MemoryCandidate {
                at,
                text: parsed.memory_candidate.text.clone(),
                importance: parsed.memory_candidate.importance,
                tags: parsed.memory_candidate.tags.clone(),
            });
        }
        self.ledger_close(round.id, RequestStatus::Adopted, "行动后评估已记录");
        self.record(
            world,
            s,
            Trace::new(
                "post_review",
                json!({"summary": parsed.outcome_record.summary}),
            )
            .request(round.id),
        );
    }

    fn settle_post_review_v2(
        &mut self,
        world: &mut World,
        s: &mut Session,
        round: &RepliedRound,
        reply: Result<ModelReply, ModelError>,
    ) {
        let Some(pending) = self.take_pending_post_review(&s.actor_id) else {
            self.ledger_close(round.id, RequestStatus::Failed, "缺少待评估的动作");
            return;
        };
        let current = if pending.chat {
            world.actor(&s.actor_id).is_some_and(|a| {
                a.actions.agent_controlled
                    && !a.needs.incapacitated()
                    && !event_arrived(a, pending.seen_cursor, None)
            })
        } else {
            still_current(world, &s.actor_id, &pending_review_stamp(&pending))
        };
        if !current {
            self.ledger_close(round.id, RequestStatus::Outdated, "世界变化，跳过事后归因");
            return;
        }
        let reply = reply.and_then(|reply| {
            reply.validate()?;
            Ok(reply)
        });
        let arguments = single_growth_call(&reply, crate::growth::POST_V2_TOOL);
        let parsed = arguments
            .as_ref()
            .and_then(|v| serde_json::to_string(v).ok())
            .and_then(|text| crate::growth::PostActionReviewV2Reply::parse(&text).ok())
            .filter(|p| p.validate().is_ok());
        let Some(parsed) = parsed else {
            self.ledger_close(round.id, RequestStatus::Failed, "事后归因结果无效");
            return;
        };
        let at = world.minutes();
        let outcome_id = format!("outcome:{}", round.id);
        let mut view = parsed.outcome_view(at);
        let referenced: std::collections::BTreeSet<String> = pending
            .pre_view
            .referenced_lessons
            .iter()
            .map(|lesson| lesson.lesson_id.clone())
            .collect();
        // 本轮真正注入主循环的教训；模型行动时看到的就是这些，没被 Pre 引用也应给弱信号。
        // 交谈回顾不涉及主循环注入，不接受基于旧注入编号的效果。
        let injected: std::collections::BTreeSet<String> = if pending.chat {
            std::collections::BTreeSet::new()
        } else {
            s.injected_lesson_ids.iter().cloned().collect()
        };
        let pre_applicable: std::collections::BTreeSet<String> = pending
            .pre_view
            .lesson_applicability
            .iter()
            .filter(|item| {
                matches!(
                    item.verdict,
                    protocol::LessonApplicabilityVerdict::Applicable
                        | protocol::LessonApplicabilityVerdict::LowConfidenceApplicable
                )
            })
            .map(|item| item.lesson_id.clone())
            .collect();
        // 动作终态回执：既给教训效果做世界锚定，也和模型归因对账。交谈回顾没有回执（Null），不锚。
        let receipt_ok = pending.receipt.get("ok").and_then(Value::as_bool);
        for effect in &parsed.outcome_record.lesson_effectiveness {
            // 世界锚定：模型自评 helpful 而回执显示动作客观没成功——世界否决这次自评，
            // 不记模型的 helpful，改记中性使用、下调置信并留反证；模型理由进痕迹便于观察误归因。
            // 缺反事实对照（不用这条教训会怎样），锚只能否决不能验证：成功时不反向加权。
            if (referenced.contains(&effect.lesson_id) || injected.contains(&effect.lesson_id))
                && receipt_ok == Some(false)
                && effect.effect == protocol::LessonEffect::Helpful
                && s.anchor_lesson_effect_world(&effect.lesson_id, &outcome_id, at, &effect.reason)
            {
                s.record_lesson_usage_post(
                    &effect.lesson_id,
                    protocol::LessonEffect::Neutral,
                    &outcome_id,
                    at,
                    "世界锚：动作未成功，helpful 自评被世界否决",
                    round.id,
                );
                self.record(
                    world,
                    s,
                    Trace::new(
                        "lesson_effect_world_anchor",
                        json!({
                            "lesson_id": effect.lesson_id,
                            "model": s.last_model.clone(),
                            "reason": effect.reason
                        }),
                    )
                    .request(round.id),
                );
                continue;
            }
            // 只评价行动前真正引用过、或本轮真正注入主循环的教训；两者都不是的不计效果。
            if !referenced.contains(&effect.lesson_id) {
                if injected.contains(&effect.lesson_id) {
                    // 注入但未被 Pre 引用：记弱信号，不进证据、不促升级。
                    s.record_lesson_effect_accelerated(
                        &effect.lesson_id,
                        effect.effect,
                        &outcome_id,
                        false,
                        at,
                    );
                    s.record_lesson_usage_post(
                        &effect.lesson_id,
                        effect.effect,
                        &outcome_id,
                        at,
                        &effect.reason,
                        round.id,
                    );
                    continue;
                }
                self.record(
                    world,
                    s,
                    Trace::new(
                        "lesson_effect_ignored_unreferenced",
                        json!({"lesson_id": effect.lesson_id, "effect": effect.effect.as_str()}),
                    )
                    .request(round.id),
                );
                continue;
            }
            let applicable = pre_applicable.contains(&effect.lesson_id);
            if effect.effect == protocol::LessonEffect::Helpful && !applicable {
                // 没判适用就用上的经验，不成其为「有帮助」的证据；只留记录供审计。
                self.record(
                    world,
                    s,
                    Trace::new(
                        "lesson_helpful_without_applicability",
                        json!({"lesson_id": effect.lesson_id}),
                    )
                    .request(round.id),
                );
                s.record_lesson_usage_post(
                    &effect.lesson_id,
                    effect.effect,
                    &outcome_id,
                    at,
                    &effect.reason,
                    round.id,
                );
                continue;
            }
            if world.features().growth_stage1_enabled
                && world.features().growth_candidate_acceleration
            {
                s.record_lesson_effect_accelerated(
                    &effect.lesson_id,
                    effect.effect,
                    &outcome_id,
                    applicable,
                    at,
                );
            } else {
                s.record_lesson_effect(&effect.lesson_id, effect.effect, &outcome_id, at);
            }
            s.record_lesson_usage_post(
                &effect.lesson_id,
                effect.effect,
                &outcome_id,
                at,
                &effect.reason,
                round.id,
            );
        }
        // 回执与模型归因对账：动作失败而模型没归因就补记，动作成功而模型谎称失败只留痕。
        let model_failed = view
            .failure_attribution
            .as_ref()
            .is_some_and(|failure| !matches!(failure.kind, protocol::FailureAttributionKind::None));
        match (receipt_ok, model_failed) {
            (Some(false), false) => {
                self.record(
                    world,
                    s,
                    Trace::new(
                        "attribution_missing",
                        json!({"model": s.last_model.clone(), "ok": false}),
                    )
                    .request(round.id),
                );
                if view.failure_attribution.as_ref().is_none_or(|failure| {
                    matches!(failure.kind, protocol::FailureAttributionKind::None)
                }) {
                    view.failure_attribution = Some(protocol::FailureAttributionView {
                        kind: protocol::FailureAttributionKind::ExecutionError,
                        lesson_id: None,
                        secondary_kind: None,
                        explanation: "运行器回执显示动作失败，模型未给出归因；补记为执行错误。"
                            .into(),
                    });
                }
            }
            (Some(true), true) => {
                self.record(
                    world,
                    s,
                    Trace::new(
                        "attribution_overclaimed",
                        json!({
                            "model": s.last_model.clone(),
                            "ok": true,
                            "kind": view.failure_attribution.as_ref().map(|f| f.kind.as_str())
                        }),
                    )
                    .request(round.id),
                );
            }
            _ => {}
        }
        let model_neglect = parsed
            .outcome_record
            .failure_attribution
            .as_ref()
            .is_some_and(|failure| {
                failure.kind == protocol::FailureAttributionKind::SurvivalNeglect
            });
        let runtime_neglect = world.features().survival_neglect_priority
            && pending
                .needs_before
                .zip(super::growth::NeedSnapshot::of(world, &s.actor_id))
                .is_some_and(|(before, after)| before.survival_drop(after))
            && pending.survival_threats.as_ref().is_some_and(|block| {
                block.has_at_least(protocol::SurvivalThreatSeverity::Moderate)
            })
            && !super::action_reflection::calls_handle_threats(
                &pending.executed_calls,
                pending.survival_threats.as_ref(),
            );
        let survival_neglect = runtime_neglect || model_neglect;
        let mut secondary_lesson = None;
        if runtime_neglect {
            let original = view.failure_attribution.take();
            if let Some(failure) = original.as_ref().filter(|failure| {
                failure.kind == protocol::FailureAttributionKind::LessonMisapplication
            }) {
                secondary_lesson = failure.lesson_id.clone();
            }
            view.failure_attribution = Some(protocol::FailureAttributionView {
                kind: protocol::FailureAttributionKind::SurvivalNeglect,
                lesson_id: original
                    .as_ref()
                    .and_then(|failure| failure.lesson_id.clone()),
                secondary_kind: original
                    .as_ref()
                    .map(|failure| failure.kind)
                    .filter(|kind| *kind == protocol::FailureAttributionKind::LessonMisapplication),
                explanation: "运行器检测到健康或饥渴下降，且本轮没有处理生存威胁".into(),
            });
        }
        if survival_neglect {
            s.behavior.survival_priority_rounds = 8;
            let streak = s.note_survival_neglect();
            self.record(
                world,
                s,
                Trace::new(
                    "survival_neglect_recorded",
                    json!({
                        "runtime": runtime_neglect,
                        "secondary_lesson": secondary_lesson.clone(),
                        "streak": streak
                    }),
                )
                .request(round.id),
            );
            if streak >= 3 {
                self.record(
                    world,
                    s,
                    Trace::new(
                        "survival_neglect_streak",
                        json!({"count": s.survival_neglect_streak}),
                    )
                    .request(round.id),
                );
            }
        } else {
            s.survival_neglect_streak = 0;
        }
        s.push_outcome(view.clone());
        if !survival_neglect {
            self.note_unapplied_lessons(world, s, round, &pending, &view);
        }
        if !survival_neglect && world.features().growth_meta_learning {
            let signals = super::misapplication::detect(
                &pending.pre_view,
                &parsed.outcome_record,
                &s.lessons,
            );
            for signal in signals {
                let Some(lesson_id) = signal.misapplied_lesson_id.clone() else {
                    continue;
                };
                s.mark_lesson_misapplied(&lesson_id, &outcome_id, at);
                self.record(
                    world,
                    s,
                    Trace::new(
                        "misapplication_detected",
                        json!({
                            "lesson_id": lesson_id,
                            "source": signal.source.as_str(),
                            "detail": signal.detail
                        }),
                    )
                    .request(round.id),
                );
                s.queue_meta_learning(&lesson_id, signal, &outcome_id, at);
            }
        }
        if let Some(lesson_id) = secondary_lesson.filter(|_| {
            world.features().survival_growth_boundary && world.features().growth_pending_lessons
        }) {
            s.queue_survival_secondary(
                &lesson_id,
                &outcome_id,
                at,
                world.features().growth_consolidation_v2,
            );
        }
        if !survival_neglect
            && world.features().growth_pending_lessons
            && !parsed.outcome_record.lesson.trim().is_empty()
        {
            s.add_pending_lesson(&parsed.outcome_record.lesson, &outcome_id, at);
            if world.features().growth_consolidation_v2 {
                s.needs_consolidation_v2 = true;
            }
        }
        let guard = crate::worldview::WorldviewGuard {
            anchors: s.worldview_anchors.clone(),
        };
        if parsed.memory_candidate.importance >= 0.3
            && !parsed.memory_candidate.text.trim().is_empty()
            && !matches!(
                guard.assess(&parsed.memory_candidate.text),
                crate::worldview::GuardOutcome::Reject(_)
            )
        {
            s.push_memory_candidate(crate::session::MemoryCandidate {
                at,
                text: parsed.memory_candidate.text.clone(),
                importance: parsed.memory_candidate.importance,
                tags: parsed.memory_candidate.tags.clone(),
            });
        }
        self.ledger_close(round.id, RequestStatus::Adopted, "行动后归因已记录");
        self.record(
            world,
            s,
            Trace::new(
                "post_review_v2",
                json!({
                    "summary": view.summary,
                    "attribution": view.failure_attribution,
                    "effects": view.lesson_effectiveness,
                    "misapplication": view.misapplication_signal
                }),
            )
            .request(round.id),
        );
        self.finish_growth_chain(world, s);
    }

    fn settle_meta_learning(
        &mut self,
        world: &mut World,
        s: &mut Session,
        round: &RepliedRound,
        reply: Result<ModelReply, ModelError>,
    ) {
        let reply = reply.and_then(|reply| {
            reply.validate()?;
            Ok(reply)
        });
        let arguments = single_growth_call(&reply, crate::growth::META_LEARNING_TOOL);
        let parsed = arguments
            .as_ref()
            .and_then(|v| serde_json::to_string(v).ok())
            .and_then(|text| crate::growth::MetaLearningReply::parse(&text).ok())
            .filter(|p| p.validate().is_ok());
        let Some(parsed) = parsed else {
            self.ledger_close(round.id, RequestStatus::Failed, "元学习结果无效");
            return;
        };
        let at = world.minutes();
        let lesson_id = parsed.meta_learning_record.original_lesson_id.clone();
        if !s.lessons.contains_key(&lesson_id) {
            self.ledger_close(round.id, RequestStatus::Failed, "元学习指向的教训不存在");
            return;
        }
        let mut record = parsed.view(at);
        record.revision.source = protocol::LessonRevisionSource::MetaLearning;
        if record.revision.action != protocol::LessonRevisionAction::NoChange {
            s.queue_lesson_revision(record.revision.clone());
        }
        if let Some(mut meta_lesson) = record.meta_lesson.clone() {
            meta_lesson.origin = protocol::LessonOrigin::Meta;
            s.queue_meta_lesson(meta_lesson.clone());
            record.meta_lesson = Some(meta_lesson);
        }
        if record.meta_unstable {
            let allowed = s.lessons.get(&lesson_id).is_some_and(|lesson| {
                crate::session::lesson_transition_allowed(
                    lesson.status,
                    protocol::LessonStatus::Unstable,
                    crate::session::LessonTransitionPath::MetaDirect,
                )
            });
            if allowed {
                s.meta_unstable_flags.insert(lesson_id.clone());
                if let Some(lesson) = s.lessons.get_mut(&lesson_id) {
                    lesson.status = protocol::LessonStatus::Unstable;
                    lesson.updated_at = at;
                }
            }
        }
        if world.features().growth_consolidation_v2
            && (record.revision.action != protocol::LessonRevisionAction::NoChange
                || record.meta_lesson.is_some())
        {
            s.needs_consolidation_v2 = true;
        }
        s.push_meta_learning(record.clone());
        self.ledger_close(round.id, RequestStatus::Adopted, "元学习修正已登记");
        self.record(
            world,
            s,
            Trace::new(
                "meta_learning",
                json!({
                    "lesson_id": lesson_id,
                    "diagnosis": record.diagnosis,
                    "action": record.revision.action,
                    "meta_unstable": record.meta_unstable
                }),
            )
            .request(round.id),
        );
        self.finish_growth_chain(world, s);
    }

    fn settle_consolidation_v2(
        &mut self,
        world: &mut World,
        s: &mut Session,
        round: &RepliedRound,
        reply: Result<ModelReply, ModelError>,
    ) {
        let reply = reply.and_then(|reply| {
            reply.validate()?;
            Ok(reply)
        });
        let argument = single_growth_call(&reply, crate::growth::CONSOLIDATION_V2_TOOL);
        let tool_calls: Vec<String> = reply
            .as_ref()
            .ok()
            .map(|reply| reply.calls.iter().map(|call| call.name.clone()).collect())
            .unwrap_or_default();
        let preview = reply
            .as_ref()
            .ok()
            .and_then(|reply| reply.calls.first())
            .map(|call| call.arguments.to_string())
            .unwrap_or_default();
        let mut error = "缺少 submit_consolidation_v2 工具调用".to_string();
        let mut parsed = None;
        if let Some(value) = argument.as_ref() {
            match serde_json::to_string(value) {
                Ok(text) => match crate::growth::ConsolidationV2Reply::parse(&text) {
                    Ok(reply) => match reply.validate() {
                        Ok(()) => parsed = Some(reply),
                        Err(reason) => error = reason,
                    },
                    Err(reason) => error = reason,
                },
                Err(reason) => error = format!("工具参数无法序列化：{reason}"),
            }
        }
        if parsed.is_none() {
            let lenient = argument
                .as_ref()
                .and_then(|value| serde_json::to_string(value).ok())
                .and_then(|text| crate::growth::ConsolidationV2Reply::parse_lenient(&text).ok());
            if let Some(reply) = lenient {
                self.record(
                    world,
                    s,
                    Trace::new(
                        "consolidation_v2_lenient",
                        json!({
                            "error": error.chars().take(600).collect::<String>(),
                            "tool_calls": tool_calls,
                        }),
                    )
                    .request(round.id),
                );
                parsed = Some(reply);
            }
        }
        let Some(parsed) = parsed else {
            self.record(
                world,
                s,
                Trace::new(
                    "consolidation_v2_invalid",
                    json!({
                        "error": error.chars().take(600).collect::<String>(),
                        "tool_calls": tool_calls,
                        "argument_preview": preview.chars().take(2400).collect::<String>(),
                    }),
                )
                .request(round.id),
            );
            if !s.consolidation_repair_done
                && self.begin_consolidation_repair(world, s, &error, &preview)
            {
                s.consolidation_repair_done = true;
                self.ledger_close(
                    round.id,
                    RequestStatus::Failed,
                    "结构化整理结果无效，已请求修复",
                );
                return;
            }
            self.ledger_close(round.id, RequestStatus::Failed, "结构化整理结果无效");
            self.finish_after_consolidation(world, s);
            return;
        };
        let at = world.minutes();
        let pending_before = s.pending_lessons.len();
        self.record(
            world,
            s,
            Trace::new(
                "consolidation_input_pending_lessons",
                json!({"count": pending_before}),
            )
            .request(round.id),
        );
        let (mut new_lessons, revisions, mut meta_lessons, usage_updates) = parsed.views(at);
        let mut used_ids = std::collections::BTreeSet::new();
        let mut adjusted_ids = 0;
        for (index, lesson) in new_lessons.iter_mut().enumerate() {
            let id = lesson.lesson_id.trim().to_string();
            if id.is_empty() || s.lessons.contains_key(&id) || used_ids.contains(&id) {
                lesson.lesson_id =
                    s.unique_lesson_id(&format!("lesson:consolidation:{}:{}", round.id, index + 1));
                adjusted_ids += 1;
            } else {
                lesson.lesson_id = id;
            }
            used_ids.insert(lesson.lesson_id.clone());
        }
        for (index, lesson) in meta_lessons.iter_mut().enumerate() {
            let id = lesson.lesson_id.trim().to_string();
            if id.is_empty() || s.lessons.contains_key(&id) || used_ids.contains(&id) {
                lesson.lesson_id =
                    s.unique_lesson_id(&format!("lesson:meta:{}:{}", round.id, index + 1));
                adjusted_ids += 1;
            } else {
                lesson.lesson_id = id;
            }
            used_ids.insert(lesson.lesson_id.clone());
        }
        if adjusted_ids > 0 {
            self.record(
                world,
                s,
                Trace::new(
                    "consolidation_lesson_ids_adjusted",
                    json!({"count": adjusted_ids}),
                )
                .request(round.id),
            );
        }
        if new_lessons.is_empty() && s.lessons.is_empty() {
            if let Some(latest) = s.consolidation_records.last() {
                for (index, lesson) in latest.lessons.iter().take(5).enumerate() {
                    let id = format!("lesson:{}:{}", round.id, index + 1);
                    new_lessons.push(protocol::LessonView {
                        lesson_id: id,
                        text: lesson.text.chars().take(160).collect(),
                        applicable_when: Vec::new(),
                        not_applicable_when: Vec::new(),
                        confidence: lesson.confidence,
                        evidence_for: Vec::new(),
                        evidence_against: Vec::new(),
                        usage_stats: Default::default(),
                        status: protocol::LessonStatus::Candidate,
                        created_at: at,
                        updated_at: at,
                        parent_lesson_id: None,
                        generation: 0,
                        origin: protocol::LessonOrigin::Direct,
                        speculative: true,
                    });
                }
            }
        }
        let pending_candidates = s.candidate_lessons_from_pending(
            at,
            world.features().growth_stage1_enabled
                && world.features().growth_candidate_acceleration,
        );
        let mut created_from_pending = 0;
        for candidate in pending_candidates {
            if let Some(existing) = new_lessons
                .iter_mut()
                .find(|lesson| crate::session::lesson_similar(&lesson.text, &candidate.text))
            {
                for evidence in candidate.evidence_for {
                    if !existing
                        .evidence_for
                        .iter()
                        .any(|item| item.outcome_id == evidence.outcome_id)
                    {
                        existing.evidence_for.push(evidence);
                    }
                }
                continue;
            }
            new_lessons.push(candidate);
            created_from_pending += 1;
        }
        self.record(
            world,
            s,
            Trace::new(
                "consolidation_created_from_pending",
                json!({"count": created_from_pending}),
            )
            .request(round.id),
        );
        let mut unconditional = 0;
        for lesson in new_lessons.iter_mut().chain(meta_lessons.iter_mut()) {
            if lesson.applicable_when.is_empty() && lesson.not_applicable_when.is_empty() {
                // 没有适用条件也没有反例的教训只作低置信候选，不升为可靠经验。
                lesson.speculative = true;
                lesson.confidence = lesson.confidence.min(0.4);
                unconditional += 1;
            }
        }
        if unconditional > 0 {
            self.record(
                world,
                s,
                Trace::new(
                    "consolidation_unconditional_lessons",
                    json!({"count": unconditional}),
                )
                .request(round.id),
            );
        }
        let total_revisions = revisions.len();
        let mut revisions_kept = Vec::new();
        let mut skipped_revisions = Vec::new();
        for revision in revisions {
            let new_status = new_lessons
                .iter()
                .chain(&meta_lessons)
                .find(|lesson| lesson.lesson_id == revision.lesson_id)
                .map(|lesson| lesson.status);
            let allowed = match new_status {
                Some(status) => {
                    if matches!(
                        status,
                        protocol::LessonStatus::Rejected | protocol::LessonStatus::Retired
                    ) {
                        Err("新教训状态不允许这类修正".to_string())
                    } else {
                        Ok(())
                    }
                }
                None => s.revision_allowed(&revision),
            };
            match allowed {
                Ok(()) => revisions_kept.push(revision),
                Err(reason) => skipped_revisions.push(json!({
                    "lesson_id": revision.lesson_id,
                    "action": revision.action,
                    "reason": reason
                })),
            }
        }
        let skipped_count = skipped_revisions.len();
        if !skipped_revisions.is_empty() {
            self.record(
                world,
                s,
                Trace::new(
                    "consolidation_skipped_revision",
                    json!({"count": skipped_count, "skipped": skipped_revisions}),
                )
                .request(round.id),
            );
        }
        let low_quality = total_revisions > 0 && skipped_count * 2 > total_revisions;
        if low_quality {
            self.record(
                world,
                s,
                Trace::new(
                    "consolidation_low_quality",
                    json!({
                        "total_revisions": total_revisions,
                        "skipped_revisions": skipped_revisions.len()
                    }),
                )
                .request(round.id),
            );
        }
        let summary = parsed.consolidation_record.period_summary.clone();
        // 事后评估留下的候选长期记忆在整理时确定性落盘，不再只靠笔记本整理那条路。
        // 入队时已把过护栏，这里再过一次是为了覆盖护栏上线前旧存档里留下的候选。
        let guard = crate::worldview::WorldviewGuard {
            anchors: s.worldview_anchors.clone(),
        };
        let mut promoted = 0;
        for candidate in std::mem::take(&mut s.memory_candidates) {
            if candidate.importance >= 0.3
                && !candidate.text.trim().is_empty()
                && !matches!(
                    guard.assess(&candidate.text),
                    crate::worldview::GuardOutcome::Reject(_)
                )
            {
                s.memory.write_consolidated(
                    &s.actor_id,
                    candidate.text,
                    candidate.importance,
                    candidate.tags,
                    Vec::new(),
                    at,
                );
                promoted += 1;
            }
        }
        if promoted > 0 {
            self.record(
                world,
                s,
                Trace::new("memory_promoted", json!({"count": promoted})).request(round.id),
            );
        }
        let lessons_in = new_lessons.len() + meta_lessons.len();
        let record = s.apply_consolidation_v2(
            &summary,
            new_lessons,
            revisions_kept,
            meta_lessons,
            usage_updates,
            at,
        );
        // 世界观护栏在 apply_consolidation_v2 内拦下否认身份锚点的教训，留痕便于观察。
        let guard_rejected = lessons_in - record.new_lessons.len() - record.meta_lessons.len();
        if guard_rejected > 0 {
            self.record(
                world,
                s,
                Trace::new(
                    "consolidation_guard_rejected",
                    json!({"lessons": guard_rejected}),
                )
                .request(round.id),
            );
        }
        if let Some(mode) = world.game_mode() {
            for lesson in record.new_lessons.iter().chain(record.meta_lessons.iter()) {
                s.note_lesson_mode(&lesson.lesson_id, Some(mode));
            }
        }
        self.ledger_close(round.id, RequestStatus::Adopted, "结构化整理已应用");
        self.record(
            world,
            s,
            Trace::new(
                "consolidation_v2",
                json!({
                    "summary": record.period_summary,
                    "lessons": record.new_lessons.len(),
                    "revisions": record.lesson_revisions.len(),
                    "meta_lessons": record.meta_lessons.len(),
                    "usage_updates": record.usage_updates.len(),
                    "low_quality": low_quality
                }),
            )
            .request(round.id),
        );
        self.finish_after_consolidation(world, s);
    }

    fn settle_lesson_lifecycle(
        &mut self,
        world: &mut World,
        s: &mut Session,
        round: &RepliedRound,
        reply: Result<ModelReply, ModelError>,
    ) {
        let reply = reply.and_then(|reply| {
            reply.validate()?;
            Ok(reply)
        });
        let arguments = single_growth_call(&reply, crate::growth::LESSON_LIFECYCLE_TOOL);
        let parsed = arguments
            .as_ref()
            .and_then(|v| serde_json::to_string(v).ok())
            .and_then(|text| crate::growth::LessonLifecycleReply::parse(&text).ok())
            .filter(|p| p.validate().is_ok());
        let Some(parsed) = parsed else {
            self.ledger_close(round.id, RequestStatus::Failed, "生命周期审计结果无效");
            s.note_lifecycle_failed(world.minutes());
            self.finish_growth_chain(world, s);
            return;
        };
        let at = world.minutes();
        let summary = parsed.lifecycle_record.period_summary.clone();
        let transitions: Vec<_> = parsed
            .lifecycle_record
            .transitions
            .into_iter()
            .filter(|transition| s.lessons.contains_key(&transition.lesson_id))
            .collect();
        let meta_transitions: Vec<_> = transitions
            .iter()
            .filter(|transition| {
                matches!(
                    transition.to_status,
                    protocol::LessonStatus::Unstable | protocol::LessonStatus::Rejected
                )
            })
            .map(|transition| (transition.lesson_id.clone(), transition.reason.clone()))
            .collect();
        let record = s.apply_lesson_lifecycle(&summary, transitions, at);
        self.ledger_close(round.id, RequestStatus::Adopted, "生命周期审计已应用");
        self.record(
            world,
            s,
            Trace::new(
                "lesson_lifecycle",
                json!({
                    "summary": record.period_summary,
                    "transitions": record.transitions.len(),
                    "retired": record.retired_lessons.len(),
                    "revived": record.revived_lessons.len(),
                    "unstable": record.unstable_lessons.len()
                }),
            )
            .request(round.id),
        );
        if world.features().growth_meta_learning {
            let outcome_id = format!("lifecycle:{}", round.id);
            for (lesson_id, reason) in meta_transitions {
                if s.lessons
                    .get(&lesson_id)
                    .is_some_and(|lesson| lesson.origin == protocol::LessonOrigin::Direct)
                {
                    s.queue_meta_learning(
                        &lesson_id,
                        protocol::MisapplicationSignalView {
                            is_misapplication: true,
                            source: protocol::MisapplicationSource::LifecycleUnstable,
                            misapplied_lesson_id: Some(lesson_id.clone()),
                            why_misapplied: None,
                            detail: reason.chars().take(120).collect(),
                        },
                        &outcome_id,
                        at,
                    );
                }
            }
        }
        self.finish_growth_chain(world, s);
    }

    fn finish_after_consolidation(&mut self, world: &World, s: &mut Session) {
        self.finish_growth_chain(world, s);
    }

    /// 人格校准：只微调 Session 里的人格倾向参数。
    fn settle_calibration(
        &mut self,
        world: &mut World,
        s: &mut Session,
        round: &RepliedRound,
        reply: Result<ModelReply, ModelError>,
    ) {
        let reply = reply.and_then(|reply| {
            reply.validate()?;
            Ok(reply)
        });
        let arguments = single_growth_call(&reply, crate::growth::CALIBRATION_TOOL);
        let parsed = arguments
            .as_ref()
            .and_then(|v| serde_json::to_string(v).ok())
            .and_then(|text| crate::growth::CalibrationReply::parse(&text).ok())
            .filter(|p| p.validate().is_ok());
        let Some(parsed) = parsed else {
            s.calibration_failures = s.calibration_failures.saturating_add(1);
            if s.calibration_failures <= crate::session::CALIBRATION_RETRIES_MAX {
                s.needs_calibration = true;
                self.record(
                    world,
                    s,
                    Trace::new(
                        "calibration_retry",
                        json!({"failures": s.calibration_failures}),
                    )
                    .request(round.id),
                );
            } else {
                self.record(
                    world,
                    s,
                    Trace::new(
                        "calibration_gave_up",
                        json!({"failures": s.calibration_failures}),
                    )
                    .request(round.id),
                );
                // 下一次整理再触发时重新给满重试次数。
                s.calibration_failures = 0;
            }
            self.ledger_close(round.id, RequestStatus::Failed, "校准结果无效");
            if s.needs_calibration {
                self.finish_growth_chain(world, s);
            }
            return;
        };
        // 世界观护栏进学习管道：校准文本否认身份锚点时不记这条记录；
        // 数值微调已有界且过校验，照常应用。空文本不算身份否认，不过护栏。
        let record_view = parsed.view(world.minutes());
        let guard = crate::worldview::WorldviewGuard {
            anchors: s.worldview_anchors.clone(),
        };
        let denied_field = ["summary", "personality_note"]
            .into_iter()
            .zip([
                record_view.summary.as_str(),
                record_view.personality_note.as_str(),
            ])
            .find(|(_, text)| {
                !text.trim().is_empty()
                    && matches!(
                        guard.assess(text),
                        crate::worldview::GuardOutcome::Reject(_)
                    )
            })
            .map(|(field, _)| field);
        apply_calibration(&mut s.personality, &parsed.calibration_record.adjustments);
        match denied_field {
            Some(field) => {
                self.record(
                    world,
                    s,
                    Trace::new("calibration_guard_rejected", json!({"field": field}))
                        .request(round.id),
                );
            }
            None => s.push_calibration(record_view),
        }
        s.calibration_rounds = 0;
        s.calibration_failures = 0;
        self.ledger_close(round.id, RequestStatus::Adopted, "人格校准已应用");
        self.record(
            world,
            s,
            Trace::new("calibration", json!({"personality": s.personality})).request(round.id),
        );
    }

    /// 请求期间外部改了安排、村民失去受控或无法行动：整条回复作废。
    fn reject_outdated(&mut self, world: &World, s: &mut Session, round: &RepliedRound) -> bool {
        let current = world.actor(&s.actor_id).is_some_and(|a| {
            a.actions.revision == round.stamp.revision
                && a.actions.agent_controlled
                && !a.needs.incapacitated()
        });
        if current {
            return false;
        }
        let input = round.usage.map_or(0, |u| u.input_tokens);
        if let Some(prefix) = round.known(round.sent_messages, input) {
            s.remember_known_prefix(prefix);
        }
        if round.kind == RequestKind::Life {
            s.messages
                .push(Message::text(Role::User, prompts::OUTDATED_BY_REVISION));
        }
        if !round.reflecting() {
            self.note_outdated(world, s, round, OutdatedCause::Revision);
        } else {
            // 整理轮被外部作废也要退避，否则下一拍立即重排同一批经历，
            // 安排反复变动时每拍都要烧一次模型调用（与失败路径同一口径）。
            s.notebook.retry_after = world.minutes() + REFLECTION_INTERVAL;
        }
        self.ledger_close(
            round.id,
            RequestStatus::Outdated,
            "外部安排已改变，回复未执行",
        );
        s.restart_wake_count();
        s.notebook.request = None;
        true
    }

    /// 整理轮次的失败只走笔记退避；生活与交谈轮次按 retry 模块的规则有界重试，用完交给用户处理。
    fn handle_model_error(
        &mut self,
        world: &mut World,
        s: &mut Session,
        round: &RepliedRound,
        failure: ModelError,
    ) {
        let error = failure.to_string();
        self.ledger_close(round.id, RequestStatus::Failed, error.clone());
        if matches!(failure, ModelError::ContextWindowExceeded { .. }) {
            self.recover_context_error(world, s, round);
            if round.reflecting() {
                s.notebook.reading_dialogue.clear();
            }
            return;
        }
        if round.reflecting() {
            let trace = Trace::new("reflection_failed", json!({"error":error})).request(round.id);
            self.record(world, s, trace);
            return;
        }
        if round.kind == RequestKind::Life {
            s.messages
                .push(Message::text(Role::User, prompts::model_failed(&error)));
        }
        self.note_model_failure(world, s, round, &failure);
    }

    /// 回复有效：记录自述与调用，执行工具，然后结束这一轮。
    fn adopt_reply(
        &mut self,
        world: &mut World,
        s: &mut Session,
        round: &RepliedRound,
        mut reply: ModelReply,
    ) {
        s.streaks.model_failures = 0;
        s.input.rejections = 0;
        let format_retry = match round.kind {
            RequestKind::Life => s.is_format_retry(&reply),
            RequestKind::Chat => s.chat.attempts > 0,
            RequestKind::Reflection
            | RequestKind::ActionReflection
            | RequestKind::PostActionReview
            | RequestKind::Calibration
            | RequestKind::PostActionReviewV2
            | RequestKind::PreActionReflectionV3
            | RequestKind::MetaLearningReview
            | RequestKind::ConsolidationV2
            | RequestKind::LessonLifecycle
            | RequestKind::AutopilotThought => false,
        };
        if round.kind == RequestKind::Life && world.features().strategy_layer {
            match world.game_mode_required_now(&s.actor_id) {
                Some(duty) => {
                    let acted = reply.calls.iter().any(|call| call.name == "mode_action");
                    if acted {
                        s.streaks.mode_duty_retry = None;
                    } else if s.streaks.mode_duty_retry.as_deref() != Some(duty.as_str()) {
                        // 轮到你交玩法选择却没交：先不执行其它动作，立刻提醒重来一次。
                        s.streaks.mode_duty_retry = Some(duty.clone());
                        s.streaks.nudge = Some(prompts::MODE_DUTY_REMINDER.into());
                        s.messages.push(Message {
                            role: Role::Assistant,
                            content: reply.thought.clone(),
                            calls: Vec::new(),
                            call_id: None,
                        });
                        self.record(
                            world,
                            s,
                            Trace::new("mode_duty_missed", json!({"duty": duty, "retry": true}))
                                .request(round.id),
                        );
                        self.ledger_close(
                            round.id,
                            RequestStatus::FormatRetry,
                            "轮到时没有交玩法选择，要求重试",
                        );
                        s.restart_wake_count();
                        return;
                    } else {
                        self.record(
                            world,
                            s,
                            Trace::new("mode_duty_missed", json!({"duty": duty, "retry": false}))
                                .request(round.id),
                        );
                    }
                }
                None => {
                    s.streaks.mode_duty_retry = None;
                }
            }
        }
        if round.kind == RequestKind::Life && world.features().action_enforcement {
            let progress = if s.behavior.stuck_episodes >= 2 {
                crate::behavior::is_locked_progress_action(&reply.calls)
            } else {
                crate::behavior::has_progress_action(&reply.calls)
            };
            if progress {
                s.behavior.clear_lookup_loop();
                s.streaks.lookup_guard_retry = false;
            } else {
                let no_progress = crate::behavior::is_lookup_only_action(&reply.calls)
                    || crate::behavior::is_wait_only_action(&reply.calls);
                let locked = s.behavior.lookup_locked();
                if no_progress && s.behavior.lookup_loop_blocked(&self.behavior_rules) {
                    let rounds = s.behavior.same_place_lookup_rounds;
                    let episodes = s.behavior.stuck_episodes;
                    self.note_unapplied_for_current_observation(world, s, round, "lookup_guard");
                    let can_retry = !s.streaks.lookup_guard_retry
                        && !locked
                        && s.wake_calls() < self.state.limits.calls_per_wake;
                    if can_retry {
                        s.streaks.lookup_guard_retry = true;
                        s.behavior.note_blocked_thought(
                            &reply.thought,
                            self.behavior_rules.max_repeated_thoughts,
                        );
                        s.streaks.nudge = Some(prompts::LOOKUP_GUARD_REMINDER.into());
                        s.messages.push(Message {
                            role: Role::Assistant,
                            content: reply.thought.clone(),
                            calls: Vec::new(),
                            call_id: None,
                        });
                        self.record(
                            world,
                            s,
                            Trace::new(
                                "lookup_guard",
                                json!({"rounds": rounds, "episodes": episodes, "retry": true}),
                            )
                            .request(round.id),
                        );
                        self.ledger_close(
                            round.id,
                            RequestStatus::FormatRetry,
                            "连续原地查看，要求先移动、做事或交谈",
                        );
                        return;
                    }
                    let episodes = s.behavior.note_lookup_stagnation();
                    let call = ToolCall {
                        id: format!("lookup-wait-{}", round.id),
                        name: "wait_for".into(),
                        arguments: json!({
                            "minutes": 5,
                            "reason": if episodes >= 2 {
                                "连续原地查看且锁定后仍无行动，先等待；下一轮只接受移动、道具或交谈"
                            } else {
                                "连续原地查看被拦下，先等待；下一轮必须移动、做事或交谈"
                            }
                        }),
                    };
                    reply.calls = vec![call];
                    if world.features().growth_meta_guard && episodes <= 2 {
                        s.push_stagnation(protocol::StagnationReviewView {
                            sim_minutes: world.minutes(),
                            clock: kernel::clock_string(world.minutes()),
                            rounds,
                            summary: format!(
                                "连续 {rounds} 轮无进展（第 {episodes} 次停滞），已强制等待并进入锁定。"
                            ),
                            questions: vec![
                                "你反复查看的是想确认什么？还需要什么信息？".into(),
                                "如果信息已经够了，下一步最小可行动作是什么？".into(),
                                "如果你在等别人先动，别人不动你怎么办？".into(),
                            ],
                        });
                    }
                    s.streaks.lookup_guard_retry = true;
                    self.record(
                        world,
                        s,
                        Trace::new(
                            "lookup_guard",
                            json!({
                                "rounds": rounds,
                                "episodes": episodes,
                                "retry": false,
                                "forced_wait": true,
                                "locked": true
                            }),
                        )
                        .request(round.id),
                    );
                }
            }
        }
        if round.kind == RequestKind::Life
            && world.features().speech_invitation_guard
            && !crate::behavior::has_speech_call(&reply.calls)
        {
            if let Some(quote) = crate::behavior::quoted_dialogue(&reply.thought) {
                s.behavior.speech_guard_rounds = 1;
                self.record(
                    world,
                    s,
                    Trace::new("speech_invitation_guard", json!({"quote": quote}))
                        .request(round.id),
                );
            }
        }
        if round.kind == RequestKind::Life
            && !format_retry
            && self.begin_action_reflection(world, s, &round.stamp, round.id, &reply, false)
        {
            self.ledger_close(round.id, RequestStatus::Adopted, "草案进入行动前自省");
            return;
        }
        if round.kind == RequestKind::Chat
            && !format_retry
            && self.begin_action_reflection(world, s, &round.stamp, round.id, &reply, true)
        {
            self.ledger_close(round.id, RequestStatus::Adopted, "发言进入行动前自省");
            return;
        }
        let assistant = Message {
            role: Role::Assistant,
            content: reply.thought.clone(),
            calls: reply.calls.clone(),
            call_id: None,
        };
        match round.kind {
            RequestKind::Reflection => s.notebook.reading_dialogue.push(assistant),
            RequestKind::Chat => {
                s.chat.commit();
                s.chat.messages.push(assistant);
            }
            RequestKind::Life => {
                s.cursors.acknowledged = s.cursors.acknowledged.max(round.stamp.seen_cursor);
                s.messages.push(assistant);
                let total = round.usage.map_or(0, |u| u.total());
                if let Some(prefix) = round.known(round.sent_messages + 1, total) {
                    s.remember_known_prefix(prefix);
                }
            }
            RequestKind::ActionReflection
            | RequestKind::PostActionReview
            | RequestKind::Calibration
            | RequestKind::PostActionReviewV2
            | RequestKind::PreActionReflectionV3
            | RequestKind::MetaLearningReview
            | RequestKind::ConsolidationV2
            | RequestKind::LessonLifecycle
            | RequestKind::AutopilotThought => {}
        }
        if !format_retry {
            note_thought(world, &s.actor_id, round.kind, &reply);
        }
        if reply.calls.is_empty() {
            self.listen_silently(world, s, round);
        }
        let outcome = self.execute_calls(world, s, round, reply.calls);
        let status = if outcome.outdated {
            RequestStatus::Outdated
        } else if format_retry {
            RequestStatus::FormatRetry
        } else {
            RequestStatus::Adopted
        };
        let detail = if outcome.outdated {
            format!("请求期间收到重要通知；{}", outcome.names)
        } else {
            outcome.names
        };
        self.ledger_close(round.id, status, detail);
        match round.kind {
            RequestKind::Life => self.finish_life_round(world, s, round, outcome.outdated),
            RequestKind::Chat => self.finish_chat_round(world, s, round, outcome.outdated),
            RequestKind::Reflection
            | RequestKind::ActionReflection
            | RequestKind::PostActionReview
            | RequestKind::Calibration
            | RequestKind::PostActionReviewV2
            | RequestKind::PreActionReflectionV3
            | RequestKind::MetaLearningReview
            | RequestKind::ConsolidationV2
            | RequestKind::LessonLifecycle
            | RequestKind::AutopilotThought => {}
        }
    }

    /// 轮到自己说话却没有任何调用：视为倾听，把轮次交给其他参与者。
    pub(super) fn listen_silently(&mut self, world: &mut World, s: &Session, round: &RepliedRound) {
        if !world.chat_turn(&s.actor_id) {
            return;
        }
        let Some(chat) = world.active_chat(&s.actor_id) else {
            return;
        };
        let command = InteractionCommand::Listen {
            interaction_id: chat.id.clone(),
        };
        let listened = world.interact(&s.actor_id, "silent-turn", round.stamp.revision, &command);
        let data = match listened {
            Ok(_) => json!({"reason":"本轮未发言，继续倾听"}),
            Err(error) => json!({"reason":"本轮未发言，倾听失败","error":error.to_string()}),
        };
        self.record(world, s, Trace::new("chat_listen", data).request(round.id));
    }

    /// 逐个执行调用；整理轮次只允许整理工具，收到重要通知后改变世界的调用退回。
    fn execute_calls(
        &mut self,
        world: &mut World,
        s: &mut Session,
        round: &RepliedRound,
        calls: Vec<ToolCall>,
    ) -> CallsOutcome {
        let important_new = world
            .actor(&s.actor_id)
            .is_some_and(|a| event_arrived(a, round.stamp.seen_cursor, None));
        let names = if calls.is_empty() {
            "没有工具调用".to_string()
        } else {
            calls
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>()
                .join("、")
        };
        let mut outdated = false;
        let mut retry_tools = std::collections::BTreeSet::new();
        for (index, call) in calls.iter().enumerate() {
            self.record(
                world,
                s,
                Trace::new("tool_call", json!(call)).request(round.id),
            );
            let name = call.name.parse::<ToolName>().ok();
            let outcome = match screen(round.kind, name, important_new) {
                Some(error) => {
                    outdated |= error.kind == ToolErrorKind::Outdated;
                    Err(error)
                }
                None => self.run_tool(world, s, round.id, index, call),
            };
            let value = match outcome {
                Ok(ToolOutcome::Complete(value)) => {
                    if name == Some(ToolName::RunActions) {
                        s.streaks.action_failures = 0;
                    }
                    if world.features().growth_pending_lessons {
                        s.mark_lessons_for_calls(std::slice::from_ref(call), world.minutes());
                    }
                    if name == Some(ToolName::SetGoal) {
                        s.behavior.goal_intent_rounds = 0;
                    }
                    json!({"ok":true,"result":value})
                }
                Ok(ToolOutcome::Pending(pending)) => {
                    if name == Some(ToolName::RunActions) {
                        s.streaks.action_failures = 0;
                    }
                    s.pending.push(pending);
                    continue;
                }
                Err(error) => {
                    if name == Some(ToolName::Interact)
                        && world.features().speech_invitation_guard
                        && error.message.contains("聊天不存在")
                    {
                        let quote = s
                            .messages
                            .iter()
                            .rev()
                            .find(|message| message.role == Role::Assistant)
                            .and_then(|message| crate::behavior::quoted_dialogue(&message.content));
                        if let Some(quote) = quote {
                            s.behavior.speech_guard_rounds = 1;
                            self.record(
                                world,
                                s,
                                Trace::new(
                                    "speech_invitation_guard",
                                    json!({"quote": quote, "error":"聊天不存在"}),
                                )
                                .request(round.id),
                            );
                        }
                    }
                    let format = error.kind == ToolErrorKind::InvalidArguments;
                    if format || name.is_some_and(ToolName::is_lookup) {
                        retry_tools.insert(call.name.clone());
                    }
                    if !round.reflecting() && error.kind != ToolErrorKind::Outdated {
                        if format && name == Some(ToolName::ReplyInvitation) {
                            self.note_failure(world, s, "reply_invitation", "回应邀请参数格式错误");
                        } else {
                            let problem = format!("{}:{}", call.name, call.arguments);
                            self.note_failure(world, s, &problem, &error.message);
                        }
                        if name == Some(ToolName::RunActions) {
                            s.shown.observation_digests.remove("visible_props");
                            self.note_action_failure(world, s);
                        }
                    }
                    error.result()
                }
            };
            let result = ToolResult {
                call,
                value,
                kind: round.kind,
            };
            self.complete_tool(world, s, result);
        }
        if round.kind == RequestKind::Life {
            s.remember_retry_tools(retry_tools);
        }
        CallsOutcome { outdated, names }
    }

    fn run_tool(
        &mut self,
        world: &mut World,
        s: &mut Session,
        request: u64,
        call_index: usize,
        call: &ToolCall,
    ) -> Result<ToolOutcome, ToolError> {
        let documents = self.documents.entry(s.actor_id.clone()).or_default();
        let mut ctx = ToolContext {
            world,
            session: s,
            index: &mut self.index,
            documents,
            request,
            call_index,
        };
        tools::execute(&mut ctx, call)
    }

    /// 当前观察下确定性适用的教训未被采用时记弱负反馈；只在停滞/失败等强信号处调用。
    fn note_unapplied_for_current_observation(
        &mut self,
        world: &World,
        s: &mut Session,
        round: &RepliedRound,
        reason: &str,
    ) {
        if !world.features().growth_lesson_injection {
            return;
        }
        let Ok((raw, _)) = crate::observation::observe(world, &s.actor_id, s.cursors.acknowledged)
        else {
            return;
        };
        let mode = world.game_mode();
        let offered: std::collections::BTreeSet<String> = s
            .lessons_for_context(&raw, 6, crate::session::LessonContextKind::Main, mode)
            .into_iter()
            .map(|lesson| lesson.lesson_id.clone())
            .collect();
        let ids: Vec<String> = s
            .applicable_lessons_for_context(&raw, crate::session::LessonContextKind::Main, mode)
            .into_iter()
            .filter(|lesson| offered.contains(&lesson.lesson_id))
            .map(|lesson| lesson.lesson_id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        s.note_lesson_unapplied(&ids);
        self.record(
            world,
            s,
            Trace::new(
                "lesson_unapplied",
                json!({"lesson_ids": ids, "reason": reason}),
            )
            .request(round.id),
        );
    }

    /// 适用条件明确命中却没被引用，且结果停滞、失败或有害时，记一次弱负反馈。
    fn note_unapplied_lessons(
        &mut self,
        world: &World,
        s: &mut Session,
        round: &RepliedRound,
        pending: &super::growth::PendingPostReview,
        outcome: &protocol::OutcomeRecordView,
    ) {
        if !world.features().growth_lesson_injection {
            return;
        }
        let stalled = matches!(
            outcome.goal_progress,
            protocol::GoalProgress::Stalled | protocol::GoalProgress::Regressed
        );
        let failed = outcome
            .failure_attribution
            .as_ref()
            .is_some_and(|failure| !matches!(failure.kind, protocol::FailureAttributionKind::None));
        let referenced: std::collections::BTreeSet<&str> = pending
            .pre_view
            .referenced_lessons
            .iter()
            .map(|lesson| lesson.lesson_id.as_str())
            .collect();
        let mut applicable: std::collections::BTreeSet<String> =
            pending.applicable_lessons.iter().cloned().collect();
        for item in &pending.pre_view.lesson_applicability {
            if matches!(
                item.verdict,
                protocol::LessonApplicabilityVerdict::Applicable
                    | protocol::LessonApplicabilityVerdict::LowConfidenceApplicable
            ) {
                applicable.insert(item.lesson_id.clone());
            }
        }
        let harmful = outcome.lesson_effectiveness.iter().any(|effect| {
            effect.effect == protocol::LessonEffect::Harmful
                && !referenced.contains(effect.lesson_id.as_str())
                && applicable.contains(&effect.lesson_id)
        });
        if !stalled && !failed && !harmful {
            return;
        }
        let ids: Vec<String> = applicable
            .into_iter()
            .filter(|id| !referenced.contains(id.as_str()))
            .collect();
        if ids.is_empty() {
            return;
        }
        s.note_lesson_unapplied(&ids);
        let reason = if stalled {
            "stalled"
        } else if failed {
            "failed"
        } else {
            "harmful"
        };
        self.record(
            world,
            s,
            Trace::new(
                "lesson_unapplied",
                json!({
                    "lesson_ids": ids,
                    "reason": reason,
                    "outcome": format!("outcome:{}", round.id)
                }),
            )
            .request(round.id),
        );
    }

    /// 生活轮次收尾：计数过时或采纳；没有调用就是本次思考结束，搁置到有新情况。
    fn finish_life_round(
        &mut self,
        world: &mut World,
        s: &mut Session,
        round: &RepliedRound,
        outdated: bool,
    ) {
        if outdated {
            self.note_outdated(world, s, round, OutdatedCause::Notice);
        } else {
            s.tally.replies = s.tally.replies.saturating_add(1);
            s.streaks.stale_streak = 0;
        }
        let last_assistant = s
            .messages
            .iter()
            .rev()
            .find(|message| message.role == Role::Assistant)
            .cloned();
        let thinking_done = s
            .messages
            .last()
            .is_some_and(|message| message.role == Role::Assistant)
            && last_assistant
                .as_ref()
                .is_some_and(|message| message.calls.is_empty());
        let guard_idle = if !outdated && world.features().action_enforcement {
            let thought = last_assistant
                .as_ref()
                .map_or("", |message| message.content.as_str());
            let calls = last_assistant
                .as_ref()
                .map_or(&[][..], |message| message.calls.as_slice());
            let locale = world.actor(&s.actor_id).map(|a| a.locus.locale.clone());
            Some(s.behavior.note_life_reply(
                thought,
                calls,
                self.behavior_rules.max_repeated_thoughts,
                locale.as_deref(),
            ))
        } else {
            None
        };
        if !thinking_done {
            if !outdated {
                s.streaks.no_action = 0;
                s.streaks.nudge = None;
            }
            return;
        }
        if let Some(idle) = guard_idle {
            if idle && s.behavior.force_wait(&self.behavior_rules) {
                let forced_rounds = s.behavior.empty_action_rounds;
                let call = ToolCall {
                    id: format!("forced-wait-{}", round.id),
                    name: "wait_for".into(),
                    arguments: json!({
                        "minutes": 1,
                        "reason": "连续空动作，系统先等待一分钟，下一轮必须提交具体动作"
                    }),
                };
                s.messages.push(Message {
                    role: Role::Assistant,
                    content: String::new(),
                    calls: vec![call.clone()],
                    call_id: None,
                });
                let outcome = self.execute_calls(world, s, round, vec![call]);
                if world.features().growth_meta_guard && forced_rounds >= 3 {
                    s.push_stagnation(protocol::StagnationReviewView {
                        sim_minutes: world.minutes(),
                        clock: kernel::clock_string(world.minutes()),
                        rounds: forced_rounds,
                        summary: format!(
                            "连续 {forced_rounds} 轮没有执行任何动作。这不是失败，是停滞。"
                        ),
                        questions: vec![
                            "你在等什么？这个等待是必要的还是习惯性的？".into(),
                            "如果你在等信息，信息什么时候会来？".into(),
                            "如果你在等别人先动，别人不动你怎么办？".into(),
                        ],
                    });
                }
                s.behavior.note_forced_wait();
                self.record(
                    world,
                    s,
                    Trace::new(
                        "forced_wait",
                        json!({
                            "rounds": forced_rounds,
                            "forced_waits": s.behavior.forced_waits,
                            "calls": outcome.names
                        }),
                    )
                    .request(round.id),
                );
                return;
            }
            if idle {
                self.record(
                    world,
                    s,
                    Trace::new(
                        "empty_action",
                        json!({
                            "rounds": s.behavior.empty_action_rounds,
                            "repeated_thought_rounds": s.behavior.repeated_thought_rounds
                        }),
                    )
                    .request(round.id),
                );
                return;
            }
        }
        if !outdated
            && s.streaks.no_action < NO_ACTION_NUDGES
            && s.wake_calls() < self.state.limits.calls_per_wake
        {
            s.streaks.no_action += 1;
            s.streaks.nudge = Some(prompts::NO_ACTION_REMINDER.into());
            self.record(
                world,
                s,
                Trace::new(
                    "no_action_reminder",
                    json!({"count": s.streaks.no_action, "calls": s.wake_calls()}),
                ),
            );
            s.memory.consolidate(world, &s.actor_id);
            return;
        }
        let delivered = s.cursors.delivered;
        retry::postpone(
            s,
            world.minutes(),
            "本次思考结束，等待新情况",
            true,
            delivered,
        );
        s.memory.consolidate(world, &s.actor_id);
    }

    /// 整理轮次收尾：刚回看了阅读内容，或这一轮只调了回看工具（回看出错也算），就继续这一批，
    /// 让模型看到结果或错误后再交 reflect；否则批次结束，失败按指数退避。
    /// 海难环岛里两人都拿 read_content 查聊天，报错后整批推迟了两小时。
    fn finish_reflection_round(&mut self, world: &World, s: &mut Session, round: &RepliedRound) {
        let dialogue = &s.notebook.reading_dialogue;
        let read_something = dialogue.last().is_some_and(|m| {
            m.role == Role::Tool
                && serde_json::from_str::<Value>(&m.content).is_ok_and(|v| {
                    v["ok"] == true
                        && (v["result"].get("reading_result").is_some()
                            || v["result"].get("context_source").is_some()
                            || v["result"].get("source").is_some())
                })
        });
        let only_looked = dialogue
            .iter()
            .rev()
            .find(|m| m.role == Role::Assistant)
            .is_some_and(|m| {
                !m.calls.is_empty()
                    && m.calls.iter().all(|c| {
                        matches!(
                            c.name.parse(),
                            Ok(ToolName::ReadContent | ToolName::ContextRead)
                        )
                    })
            });
        let continue_reading =
            (read_something || only_looked) && dialogue.len() <= READING_DIALOGUE_MAX;
        if continue_reading {
            return;
        }
        if s.notebook.request.take().is_none() {
            self.finish_growth_chain(world, s);
            return;
        }
        let book = &mut s.notebook;
        book.reading_dialogue.clear();
        book.failures = book.failures.saturating_add(1);
        book.retry_after = retry::reflection_retry_after(world.minutes(), book.failures);
        let data = json!({
            "retry_after": book.retry_after,
            "through_event": book.through_event
        });
        self.record(
            world,
            s,
            Trace::new("reflection_deferred", data).request(round.id),
        );
        self.finish_growth_chain(world, s);
    }

    pub(super) fn advance_consolidation(&mut self, world: &World, s: &mut Session) -> bool {
        if !world.features().growth_consolidation_v2 || !s.needs_consolidation_v2 {
            return false;
        }
        if self.begin_consolidation_v2(world, s) {
            s.needs_consolidation_v2 = false;
            s.consolidation_retries = 0;
        } else {
            s.consolidation_retries = s.consolidation_retries.saturating_add(1);
            self.record(
                world,
                s,
                Trace::new(
                    "consolidation_retry",
                    json!({"attempt": s.consolidation_retries}),
                ),
            );
            if s.consolidation_retries >= 3 {
                s.needs_consolidation_v2 = false;
                s.consolidation_retries = 0;
                self.record(
                    world,
                    s,
                    Trace::new("growth_gave_up", json!({"kind": "consolidation"})),
                );
            }
        }
        true
    }

    pub(super) fn finish_growth_chain(&mut self, world: &World, s: &mut Session) {
        if !world.features().growth
            && !world.features().growth_consolidation_v2
            && !world.features().growth_meta_learning
            && !world.features().growth_lesson_lifecycle
        {
            return;
        }
        if self.survival_priority(world, s) {
            if s.second_order_deferred_at.is_none() {
                s.second_order_deferred_at = Some(world.minutes());
                self.record(
                    world,
                    s,
                    Trace::new("second_order_deferred_survival", json!({})),
                );
            }
            return;
        }
        if world.features().strategy_layer
            && (world.game_mode_defer_growth()
                || world.game_mode_required_now(&s.actor_id).is_some())
        {
            if s.second_order_deferred_at.is_none() {
                s.second_order_deferred_at = Some(world.minutes());
                self.record(world, s, Trace::new("growth_deferred_mode", json!({})));
            }
            return;
        }
        if s.second_order_deferred_at.take().is_some() {
            self.record(world, s, Trace::new("second_order_resumed", json!({})));
        }
        if self.advance_meta_learning(world, s) {
            return;
        }
        if self.advance_consolidation(world, s) {
            return;
        }
        if world.features().growth_lesson_lifecycle
            && s.lifecycle_time_due(
                world.minutes(),
                self.growth_rules.lesson_lifecycle_minutes,
                self.growth_rules.lesson_lifecycle_periods,
            )
            // 值得审计才发起：教训库空、没有不稳定标记与待审信号、或相比上次
            // 审计没有新变化时跳过，省掉这次「到点就整理」的模型调用。
            && (!world.features().growth_worthwhile_gate || s.lifecycle_audit_pending())
        {
            if !self.begin_lesson_lifecycle(world, s) {
                s.note_lifecycle_failed(world.minutes());
            }
            return;
        }
        if s.needs_calibration && self.begin_calibration(world, s) {
            s.needs_calibration = false;
        }
    }

    pub(super) fn advance_meta_learning(&mut self, world: &World, s: &mut Session) -> bool {
        if !world.features().growth_meta_learning
            || !s.action_reflection
            || s.in_flight.is_some()
            || s.pending_meta_learning.is_empty()
        {
            return false;
        }
        if !s.meta_learning_quota_available(self.growth_rules.meta_learning_max_per_period) {
            if !s.meta_quota_noted {
                s.meta_quota_noted = true;
                self.record(
                    world,
                    s,
                    Trace::new(
                        "meta_learning_quota_exhausted",
                        json!({
                            "pending": s.pending_meta_learning.len(),
                            "max": self.growth_rules.meta_learning_max_per_period
                        }),
                    ),
                );
            }
            return false;
        }
        while let Some(pending) = s.take_meta_learning() {
            let Some(lesson) = s.lessons.get(&pending.lesson_id) else {
                self.record(
                    world,
                    s,
                    Trace::new(
                        "meta_learning_skipped",
                        json!({"lesson_id": pending.lesson_id, "reason": "lesson_missing"}),
                    ),
                );
                continue;
            };
            if lesson.origin == protocol::LessonOrigin::Meta {
                self.record(
                    world,
                    s,
                    Trace::new(
                        "meta_learning_recursion_blocked",
                        json!({"lesson_id": pending.lesson_id}),
                    ),
                );
                continue;
            }
            if self.begin_meta_learning(
                world,
                s,
                &pending.lesson_id,
                &pending.signal,
                &pending.outcome_id,
            ) {
                s.note_meta_learning_started();
                return true;
            }
            s.requeue_meta_learning(pending);
            return false;
        }
        false
    }

    pub(super) fn survival_priority(&self, world: &World, s: &Session) -> bool {
        if s.autopilot.active {
            return true;
        }
        world.actor(&s.actor_id).is_some_and(|actor| {
            observation::survival_emergency(world, &s.actor_id, actor, &self.behavior_rules)
                .is_some()
        })
    }
}

/// 执行前退回的调用：本轮次不开放的工具，以及收到重要通知后改变世界的调用。
/// 未知工具名不在这里处理，交给执行入口报错。
fn pending_review_stamp(pending: &super::growth::PendingPostReview) -> RequestStamp {
    RequestStamp {
        id: 0,
        epoch: 0,
        revision: pending.revision,
        seen_cursor: pending.seen_cursor,
        sim_minutes: pending.sim_minutes,
        reserved_tokens: 0,
        day: 0,
        sent_bytes: 0,
        prefix_digest: 0,
        kind: RequestKind::PostActionReview,
    }
}

fn last_chat_tool_result(s: &Session) -> Value {
    s.chat
        .messages
        .iter()
        .rev()
        .find(|message| message.role == Role::Tool)
        .and_then(|message| serde_json::from_str::<Value>(&message.content).ok())
        .unwrap_or(Value::Null)
}

fn single_growth_call(reply: &Result<ModelReply, ModelError>, tool: &str) -> Option<Value> {
    let reply = reply.as_ref().ok()?;
    let mut calls = reply.calls.iter().filter(|c| c.name == tool);
    let call = calls.next()?;
    if calls.next().is_some() {
        return None;
    }
    Some(call.arguments.clone())
}

fn apply_calibration(
    personality: &mut protocol::PersonalityView,
    adjustments: &[crate::growth::Adjustment],
) {
    for adjustment in adjustments {
        let delta = adjustment.delta.clamp(-0.1, 0.1);
        let target = match adjustment.dimension {
            crate::growth::CalibrationDimension::Caution => &mut personality.caution,
            crate::growth::CalibrationDimension::TrustBaseline => &mut personality.trust_baseline,
            crate::growth::CalibrationDimension::Exploration => &mut personality.exploration,
            crate::growth::CalibrationDimension::SocialInitiative => {
                &mut personality.social_initiative
            }
            crate::growth::CalibrationDimension::ReflectionConfidence => {
                &mut personality.reflection_confidence
            }
        };
        *target = (*target + delta).clamp(0.0, 1.0);
    }
}

/// 自省期间没有换人、失去控制或收到重要通知；地点/道具的普通变化仍由执行时校验。
fn still_current(world: &World, actor: &str, stamp: &RequestStamp) -> bool {
    world.actor(actor).is_some_and(|a| {
        a.actions.revision == stamp.revision
            && a.actions.agent_controlled
            && !a.needs.incapacitated()
            && !event_arrived(a, stamp.seen_cursor, None)
    })
}

fn screen(kind: RequestKind, name: Option<ToolName>, important_new: bool) -> Option<ToolError> {
    if name.is_some_and(|n| !n.allowed_in(kind)) {
        let rule = match kind {
            RequestKind::Reflection => prompts::REFLECTION_TOOLS_ONLY,
            RequestKind::Chat => prompts::CHAT_TOOLS_ONLY,
            RequestKind::Life => prompts::LIFE_TOOLS_ONLY,
            RequestKind::ActionReflection
            | RequestKind::PostActionReview
            | RequestKind::Calibration
            | RequestKind::PostActionReviewV2
            | RequestKind::PreActionReflectionV3
            | RequestKind::MetaLearningReview
            | RequestKind::ConsolidationV2
            | RequestKind::LessonLifecycle
            | RequestKind::AutopilotThought => prompts::LIFE_TOOLS_ONLY,
        };
        return Some(ToolError::new(ToolErrorKind::NotAllowed, rule));
    }
    (important_new && name.is_some_and(ToolName::changes_world))
        .then(|| ToolError::new(ToolErrorKind::Outdated, prompts::STALE_AFTER_NOTICE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::budget::{Account, Limits};
    use crate::session::Session;
    use kernel::{props::Catalog, Topology, World};
    use std::collections::BTreeMap;

    fn exhausted_runtime() -> (World, ResidentRuntime, Session) {
        let data: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/two_places.json")).unwrap();
        let catalog = Catalog::from_json(include_str!("../../tests/fixtures/props.json")).unwrap();
        let rules =
            protocol::NeedRules::parse(include_str!("../../tests/fixtures/needs_rules.json"))
                .unwrap();
        let mut world = World::new(
            Topology::from_json(&data.to_string(), &catalog).unwrap(),
            420.0,
            rules,
        );
        world.spawn("r1", "阿树", "loc_a").unwrap();
        world.enable_agent("r1").unwrap();
        world.set_features(protocol::FeatureFlags {
            growth: true,
            growth_consolidation_v2: true,
            ..Default::default()
        });
        let limits = Limits::default();
        let mut session = Session::new(1, "r1", "先观察");
        session.action_reflection = true;
        session.needs_consolidation_v2 = true;
        session.daily = Account {
            day: kernel::calendar::day_index(420.0),
            calls: 0,
            tokens: limits.tokens_per_day,
            input_tokens: 0,
            cache_hit_tokens: 0,
        };
        let state = crate::runtime::RuntimeState {
            schema_version: 1,
            epoch: 1,
            next_request: 0,
            next_session: 1,
            sessions: BTreeMap::from([("r1".into(), session.clone())]),
            limits,
            lifetime: Account::default(),
            last_dispatched: None,
            bytes_per_token: 3.5,
            requests: Default::default(),
        };
        let mut runtime = crate::runtime::ResidentRuntime::with_state(state).unwrap();
        let session = runtime.state.sessions.remove("r1").unwrap();
        (world, runtime, session)
    }

    #[test]
    fn consolidation_retries_three_times_then_gives_up() {
        let (world, mut runtime, mut session) = exhausted_runtime();
        for _ in 0..3 {
            assert!(runtime.advance_consolidation(&world, &mut session));
        }
        assert!(!session.needs_consolidation_v2);
        assert_eq!(session.consolidation_retries, 0);
        let trace = runtime.drain_trace();
        let retries: Vec<_> = trace
            .iter()
            .filter(|record| record.event == "consolidation_retry")
            .collect();
        assert_eq!(retries.len(), 3);
        assert!(retries
            .windows(2)
            .all(|pair| pair[0].sim_minutes == pair[1].sim_minutes));
        assert!(trace.iter().any(|record| record.event == "growth_gave_up"));
        assert!(!runtime.advance_consolidation(&world, &mut session));
        assert!(runtime.drain_trace().is_empty());
    }

    #[test]
    fn survival_priority_defers_meta_learning_until_recovered() {
        let (mut world, mut runtime, mut session) = exhausted_runtime();
        world.set_features(protocol::FeatureFlags {
            growth: true,
            growth_consolidation_v2: true,
            growth_post_review_v2: true,
            growth_meta_learning: true,
            ..Default::default()
        });
        session.needs_consolidation_v2 = false;
        session.daily.tokens = 0;
        session.lessons.insert(
            "l1".into(),
            protocol::LessonView {
                lesson_id: "l1".into(),
                text: "先看再动".into(),
                applicable_when: Vec::new(),
                not_applicable_when: Vec::new(),
                confidence: 0.5,
                evidence_for: Vec::new(),
                evidence_against: Vec::new(),
                usage_stats: Default::default(),
                status: protocol::LessonStatus::Supported,
                created_at: 0.0,
                updated_at: 0.0,
                parent_lesson_id: None,
                generation: 0,
                origin: protocol::LessonOrigin::Direct,
                speculative: false,
            },
        );
        session.queue_meta_learning(
            "l1",
            protocol::MisapplicationSignalView {
                is_misapplication: true,
                source: protocol::MisapplicationSource::Explicit,
                misapplied_lesson_id: Some("l1".into()),
                why_misapplied: None,
                detail: "测试".into(),
            },
            "outcome:1",
            430.0,
        );
        session.autopilot.active = true;
        runtime.finish_growth_chain(&world, &mut session);
        assert_eq!(session.pending_meta_learning.len(), 1);
        assert!(session.in_flight.is_none());
        assert!(session.second_order_deferred_at.is_some());
        assert!(runtime
            .drain_trace()
            .iter()
            .any(|record| record.event == "second_order_deferred_survival"));

        session.autopilot.active = false;
        runtime.finish_growth_chain(&world, &mut session);
        assert!(session.pending_meta_learning.is_empty());
        assert!(session
            .in_flight
            .as_ref()
            .is_some_and(|stamp| stamp.kind == RequestKind::MetaLearningReview));
        assert!(runtime
            .drain_trace()
            .iter()
            .any(|record| record.event == "second_order_resumed"));
    }

    /// 世界锚定：动作回执 ok=false 时，模型对 referenced 教训的 helpful 自评被世界否决——
    /// 不记 helpful，改记中性使用、下调置信并留反证；痕迹里留下模型理由。
    #[test]
    fn world_anchor_denies_helpful_self_rating_when_action_failed() {
        let (mut world, mut runtime, mut session) = exhausted_runtime();
        session.needs_consolidation_v2 = false;
        session.last_model = Some("test-model".into());
        let lesson = protocol::LessonView {
            lesson_id: "l1".into(),
            text: "先看再动".into(),
            applicable_when: Vec::new(),
            not_applicable_when: Vec::new(),
            confidence: 0.5,
            evidence_for: Vec::new(),
            evidence_against: Vec::new(),
            usage_stats: Default::default(),
            status: protocol::LessonStatus::Supported,
            created_at: 0.0,
            updated_at: 0.0,
            parent_lesson_id: None,
            generation: 0,
            origin: protocol::LessonOrigin::Direct,
            speculative: false,
        };
        session.lessons.insert("l1".into(), lesson.clone());
        // 回顾期间世界没有新通知：修订号与游标都取当前值。
        let (revision, seen_cursor) = {
            let actor = world.actor("r1").unwrap();
            (actor.actions.revision, actor.journal.cursor())
        };
        let mut pre_view = json!({
            "sim_minutes": 420.0,
            "clock": kernel::clock_string(420.0),
            "internal_thought": "",
            "self_question": "",
            "predicted_outcome": "按教训做应该稳。",
            "goal_alignment": "high",
            "risk": "low",
            "risk_note": "",
            "alternative_considered": "",
            "correction_needed": false,
            "confidence": 0.5,
            "reason": "",
            "memory_note": "",
        });
        pre_view["referenced_lessons"] = serde_json::to_value(vec![lesson]).unwrap();
        let pending = crate::runtime::growth::PendingPostReview {
            pre_view: serde_json::from_value(pre_view).unwrap(),
            executed_calls: Vec::new(),
            revision,
            seen_cursor,
            sim_minutes: 420.0,
            chat: false,
            needs_before: None,
            survival_threats: None,
            applicable_lessons: Vec::new(),
            receipt: json!({"ok": false, "detail": "动作条件不满足，世界否决"}),
        };
        runtime.pending_post_reviews.insert("r1".into(), pending);
        let round = RepliedRound {
            id: 7,
            stamp: RequestStamp {
                id: 7,
                epoch: 1,
                revision,
                seen_cursor,
                sim_minutes: 420.0,
                reserved_tokens: 0,
                day: 0,
                sent_bytes: 0,
                prefix_digest: 0,
                kind: RequestKind::PostActionReviewV2,
            },
            kind: RequestKind::PostActionReviewV2,
            sent_messages: 0,
            usage: None,
        };
        let reply = ModelReply {
            thought: String::new(),
            calls: vec![ToolCall {
                id: "c1".into(),
                name: crate::growth::POST_V2_TOOL.into(),
                arguments: json!({
                    "outcome_record": {
                        "summary": "动作失败，没到目的地。",
                        "prediction_accuracy": "optimistic",
                        "goal_progress": "stalled",
                        "goal_note": "目标没推进。",
                        "unexpected_effects": [],
                        "lesson": "",
                        "confidence_delta": 0.0,
                        "failure_attribution": {"kind": "execution_error", "explanation": "世界条件不满足。"},
                        "lesson_effectiveness": [
                            {"lesson_id": "l1", "effect": "helpful", "reason": "我以为按教训做就稳了。"}
                        ],
                        "misapplication_signal": null
                    },
                    "memory_candidate": {"text": "", "importance": 0.0, "tags": []}
                }),
            }],
            usage: None,
            model: None,
        };
        runtime.settle_post_review_v2(&mut world, &mut session, &round, Ok(reply));

        let anchored = session.lessons.get("l1").unwrap();
        // 0.5 起步，世界锚定罚 0.05（LESSON_WORLD_ANCHOR_PENALTY）。
        assert!((anchored.confidence - 0.45).abs() < 1e-9);
        assert_eq!(anchored.usage_stats.neutral, 1);
        assert_eq!(anchored.usage_stats.helpful, 0);
        assert_eq!(
            anchored.usage_stats.evaluated_by.as_deref(),
            Some("test-model")
        );
        assert_eq!(anchored.evidence_against.len(), 1);
        let evidence = &anchored.evidence_against[0];
        assert!(evidence.note.contains("世界锚"));
        assert!(evidence.note.contains("我以为按教训做就稳了。"));
        // 使用记录按中性入账，不采信模型的 helpful。
        let usage = session.lesson_usage_feedback.last().unwrap();
        assert_eq!(usage.effect, Some(protocol::LessonEffect::Neutral));
        assert_eq!(usage.outcome_id, "outcome:7");
        // 回顾照常落档，世界否决单独留痕。
        assert_eq!(session.outcome_records.len(), 1);
        let trace = runtime.drain_trace();
        assert!(trace
            .iter()
            .any(|record| record.event == "lesson_effect_world_anchor"));
    }
}
