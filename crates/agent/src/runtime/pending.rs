//! 待完成工具的结算：动作组、双方互动与等待结束后，把结果写回对应的对话。
use super::{event_arrived, RequestKind, ResidentRuntime, Trace};
use crate::{
    conversation::{Message, Role, ToolCall},
    session::{PendingTool, Session},
    tools::ToolName,
    NO_RESIDENT,
};
use kernel::World;
use protocol::{GroupStatus, InteractionStatus};
use serde_json::{json, Value};

/// 一个工具调用的结果；整理轮次的结果只进整理对话，不进生活会话。
pub(super) struct ToolResult<'a> {
    pub call: &'a ToolCall,
    pub value: Value,
    pub kind: RequestKind,
}

impl ResidentRuntime {
    /// 整理与交谈轮次的工具结果不进生活会话，只进各自的对话；都记轨迹。
    pub(super) fn complete_tool(&mut self, world: &World, s: &mut Session, result: ToolResult) {
        let bounded = crate::context::input::tool_result(&mut s.input, result.value.clone());
        let message = Message::result(&result.call.id, bounded);
        match result.kind {
            RequestKind::Life => s.messages.push(message),
            RequestKind::Chat => s.chat.messages.push(message),
            RequestKind::Reflection => {
                let allowed = result
                    .call
                    .name
                    .parse::<ToolName>()
                    .is_ok_and(|n| n.allowed_in(RequestKind::Reflection));
                if s.notebook.request.is_some() && allowed {
                    s.notebook.reading_dialogue.push(message);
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
        let data = json!({
            "call_id": result.call.id,
            "name": result.call.name,
            "result": result.value
        });
        self.record(
            world,
            s,
            Trace::new("tool_result", data).request(s.last_request_id),
        );
    }

    pub(super) fn resolve_pending(&mut self, world: &mut World, s: &mut Session) {
        if world.actor(&s.actor_id).is_none() {
            self.pause_fault(world, s, NO_RESIDENT, None);
            return;
        }
        self.react_to_notices(world, s);
        self.react_to_arrivals(world, s);
        let mut finished = false;
        for pending in std::mem::take(&mut s.pending) {
            let settled = match &pending {
                PendingTool::Interaction {
                    call,
                    interaction_id,
                } => self.settle_interaction(world, s, call, interaction_id),
                PendingTool::Actions {
                    call,
                    group_id,
                    reported_running,
                } => self.settle_actions(world, s, call, group_id, *reported_running),
                PendingTool::Wait {
                    call,
                    until,
                    after_cursor,
                    event,
                    invitation,
                    gated,
                } => self.settle_wait(
                    world,
                    s,
                    call,
                    (*until, *after_cursor, *event),
                    invitation.as_deref(),
                    *gated,
                ),
            };
            if settled {
                finished = true;
            } else {
                s.pending.push(pending);
            }
        }
        if finished {
            s.restart_wake_count();
            s.memory.consolidate(world, &s.actor_id);
        }
    }

    fn settle_interaction(
        &mut self,
        world: &World,
        s: &mut Session,
        call: &ToolCall,
        interaction_id: &str,
    ) -> bool {
        let Some(item) = world.interactions().of(&s.actor_id, interaction_id) else {
            self.pause_fault(world, s, "待完成工具找不到双方互动", None);
            return false;
        };
        if !item.status.terminal() {
            return false;
        }
        let success = item.status == InteractionStatus::Succeeded;
        if success && world.features().growth_pending_lessons {
            s.mark_lessons_for_calls(std::slice::from_ref(call), world.minutes());
        }
        if success && world.features().growth_meta_guard {
            s.behavior.successful_outcomes = s.behavior.successful_outcomes.saturating_add(1);
            s.behavior.lifetime_successful_outcomes =
                s.behavior.lifetime_successful_outcomes.saturating_add(1);
        }
        let value = json!({"ok":success,"interaction":item});
        if let Some(pending) = self.pending_post_review(&s.actor_id).cloned() {
            self.begin_post_review(world, s, &pending, value.clone());
        }
        self.complete_tool(
            world,
            s,
            ToolResult {
                call,
                value,
                kind: RequestKind::Life,
            },
        );
        true
    }

    fn settle_actions(
        &mut self,
        world: &World,
        s: &mut Session,
        call: &ToolCall,
        group_id: &str,
        reported_running: bool,
    ) -> bool {
        let Some(group) = world.action_group(&s.actor_id, group_id).cloned() else {
            self.pause_fault(world, s, "待完成工具找不到世界动作组", None);
            return false;
        };
        if group.status == GroupStatus::Running {
            return false;
        }
        if reported_running && !crate::context::paired(&s.messages) {
            return false;
        }
        if group.status == GroupStatus::Failed {
            let error = group
                .results
                .iter()
                .find_map(|r| r.reason.as_deref())
                .unwrap_or("动作失败");
            self.note_failure(world, s, &call.arguments.to_string(), error);
            s.shown.observation_digests.remove("visible_props");
            self.note_action_failure(world, s);
        } else if group.status == GroupStatus::Succeeded {
            s.streaks.failures = Default::default();
            s.streaks.action_failures = 0;
            if world.features().growth_pending_lessons {
                s.mark_lessons_for_calls(std::slice::from_ref(call), world.minutes());
            }
            if world.features().growth_meta_guard {
                s.behavior.successful_outcomes = s.behavior.successful_outcomes.saturating_add(1);
                s.behavior.lifetime_successful_outcomes =
                    s.behavior.lifetime_successful_outcomes.saturating_add(1);
            }
        }
        if s.autopilot.active
            && matches!(group.status, GroupStatus::Failed | GroupStatus::Interrupted)
        {
            let reason = group
                .results
                .iter()
                .find_map(|result| result.reason.as_deref())
                .unwrap_or("补给动作未完成");
            s.autopilot.active = false;
            s.autopilot.cooldown_until = Some(world.minutes() + 5.0);
            self.record(
                world,
                s,
                Trace::new(
                    "autopilot_interrupted",
                    json!({"reason": "补给动作失败", "error": reason}),
                ),
            );
        }
        if group.status != GroupStatus::Running && s.advance_plan(&group, world.minutes()) {
            s.replan_note =
                Some("计划步骤已经变化；先看新的步骤状态，再决定继续、替换还是暂停目标".into());
        }
        if group.status == GroupStatus::Failed {
            s.replan_note =
                Some("上一次动作失败；重读回执，保留已完成步骤，改走替代步骤或先处理阻断".into());
        }
        let value = json!({"ok":group.status==GroupStatus::Succeeded,"group":group});
        if reported_running {
            s.messages.push(Message::text(
                Role::User,
                json!({"action_result":value}).to_string(),
            ));
            self.record(world, s, Trace::new("action_result", value));
            return true;
        }
        if let Some(pending) = self.pending_post_review(&s.actor_id).cloned() {
            self.begin_post_review(world, s, &pending, value.clone());
        }
        self.complete_tool(
            world,
            s,
            ToolResult {
                call,
                value,
                kind: RequestKind::Life,
            },
        );
        true
    }

    fn settle_wait(
        &mut self,
        world: &World,
        s: &mut Session,
        call: &ToolCall,
        (until, after_cursor, event): (f64, u64, Option<protocol::FactKind>),
        invitation: Option<&str>,
        gated: bool,
    ) -> bool {
        let Some(actor) = world.actor(&s.actor_id) else {
            return false;
        };
        let occurred = event_arrived(actor, after_cursor, event)
            || super::arrivals::relevant_arrival(world, s, after_cursor);
        if world.minutes() < until && !occurred && !world.chat_turn(&s.actor_id) {
            return false;
        }
        if gated {
            // 空闲门控的等待是代码代模型放的：结束时不写回执、不污染会话历史。
            // 有新事件或轮到发言就静默解除，主循环接着发真请求；
            // 什么都没发生也静默解除，由主循环决定续排还是发请求。
            return true;
        }
        let mut value = json!({
            "ok": true,
            "at": world.minutes(),
            "woke_by": if occurred { "event" } else { "deadline" },
            "event_cursor": actor.journal.cursor()
        });
        if let Some(item) = invitation.and_then(|id| world.interactions().of(&s.actor_id, id)) {
            value["invitation"] = crate::interaction::observation(world, &s.actor_id, item);
            value["replied"] = json!(item.status != InteractionStatus::Offered);
        }
        self.complete_tool(
            world,
            s,
            ToolResult {
                call,
                value,
                kind: RequestKind::Life,
            },
        );
        true
    }
}
