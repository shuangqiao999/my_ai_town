use super::{pending::ToolResult, thought::note_thought, RequestStatus, ResidentRuntime, Trace};
use crate::{
    conversation::{Message, ModelError, ModelReply, Role, ToolCall},
    observation, prompts,
    session::{AutopilotState, Session},
    tools::{self, ToolContext, ToolOutcome},
};
use kernel::World;
use protocol::{AutopilotThoughtView, FactKind, Need, RequestKind};
use serde_json::json;

impl ResidentRuntime {
    pub(super) fn autopilot_tick(&mut self, world: &mut World, s: &mut Session) -> bool {
        let eat_drink = world.features().survival_autopilot_eat_drink;
        let sleep_auto = world.features().survival_autopilot_sleep;
        if !eat_drink && !sleep_auto {
            if s.autopilot.active {
                s.autopilot.active = false;
                s.autopilot.cooldown_until = None;
                self.record(
                    world,
                    s,
                    Trace::new(
                        "autopilot_interrupted",
                        json!({"reason": "自动生存开关已关闭"}),
                    ),
                );
            }
            return false;
        }
        if s.in_flight.is_some()
            || s.pending
                .iter()
                .any(crate::session::PendingTool::blocks_request)
            || s.pause_reason().is_some()
            || self.pending_post_review(&s.actor_id).is_some()
        {
            return false;
        }
        let Some(actor) = world.actor(&s.actor_id) else {
            return false;
        };
        if actor.needs.body.dead
            || actor.possession.is_some()
            || !actor.actions.agent_controlled
            || !actor.present()
        {
            if s.autopilot.active {
                s.autopilot.active = false;
                self.record(
                    world,
                    s,
                    Trace::new("autopilot_interrupted", json!({"reason": "无法自主行动"})),
                );
            }
            return false;
        }
        let switches = world.physiology();
        let water = if switches.water {
            actor.needs.water.value
        } else {
            100.0
        };
        let fullness = if switches.fullness {
            actor.needs.fullness.value
        } else {
            100.0
        };
        let energy = if switches.energy {
            actor.needs.energy.value
        } else {
            100.0
        };
        let critical = eat_drink
            && (actor.needs.incapacitated()
                || (switches.water && water <= self.behavior_rules.survival_critical_threshold)
                || (switches.fullness && fullness <= self.behavior_rules.survival_critical_threshold));
        // 睡觉自动航路：精力紧急就自己去找床，不经模型。
        let sleep_urgent = sleep_auto
            && switches.energy
            && energy <= self.behavior_rules.survival_emergency_threshold;
        let urgent = critical
            || (eat_drink
                && ((switches.water && water <= self.behavior_rules.survival_emergency_threshold)
                    || (switches.fullness
                        && fullness <= self.behavior_rules.survival_emergency_threshold)))
            || sleep_urgent;
        let can_move = actor.needs.can_move();
        let cursor = actor.journal.cursor();
        let name = actor.name.clone();
        if !s.autopilot.active {
            if !urgent {
                return false;
            }
            if s.autopilot
                .cooldown_until
                .is_some_and(|until| world.minutes() < until)
            {
                return if critical {
                    self.autopilot_wait_help(world, s, "自动处理刚被打断，等待救助")
                } else {
                    false
                };
            }
            s.autopilot = AutopilotState {
                active: true,
                started_at: Some(world.minutes()),
                last_notice_cursor: Some(cursor),
                ..Default::default()
            };
            s.cancel_sleep();
            self.record(
                world,
                s,
                Trace::new(
                    "autopilot_triggered",
                    json!({"water": water, "fullness": fullness, "energy": energy, "critical": critical, "sleep": sleep_urgent}),
                ),
            );
        } else {
            s.cancel_sleep();
            if conflict_notice(world, s, cursor) {
                return self.interrupt_autopilot(world, s, "受到攻击或主动冲突");
            }
            if other_survival_notice(world, s, cursor, &name) {
                return self.interrupt_autopilot(world, s, "他人生存威胁通知");
            }
            s.autopilot.last_notice_cursor = Some(cursor);
            if !urgent {
                s.autopilot.active = false;
                self.queue_autopilot_thought(world, s);
                self.record(world, s, Trace::new("autopilot_completed", json!({})));
                return true;
            }
        }
        let need = if eat_drink {
            choose_need(
                water,
                fullness,
                critical,
                switches.water,
                switches.fullness,
                self.behavior_rules.survival_emergency_threshold,
            )
        } else {
            None
        };
        let Some(need) = need else {
            // 吃喝不紧急（或开关关了）：精力紧急就自己去找床。
            if sleep_urgent {
                return self.autopilot_sleep(world, s);
            }
            if critical {
                return self.autopilot_wait_help(world, s, "无法判断可执行的吃喝补给，等待救助");
            }
            s.autopilot.active = false;
            return false;
        };
        let target = {
            let actor = world.actor(&s.actor_id).expect("刚检查过");
            observation::autopilot_supply(world, &s.actor_id, actor, need)
        };
        let Some(target) = target else {
            if critical {
                return self.autopilot_wait_help(world, s, "附近没有可用补给，等待救助");
            }
            return self.interrupt_autopilot(world, s, "没有可达补给点");
        };
        s.autopilot.target_locale = Some(target.locale.clone());
        s.autopilot.target_prop = Some(target.prop_id.clone());
        s.autopilot.target_verb = Some(target.verb.clone());
        s.autopilot.target_need = Some(
            match need {
                Need::Water => "water",
                Need::Fullness => "fullness",
                _ => "",
            }
            .into(),
        );
        if !target.here && !can_move {
            return self.autopilot_wait_help(world, s, "无法移动到补给点，等待救助");
        }
        let (call, label) = self.autopilot_target_call(world, s, &target);
        match self.run_autopilot_call(world, s, call, &label) {
            Ok(()) => true,
            Err(()) if critical => self.autopilot_wait_help(world, s, "补给动作失败，等待救助"),
            Err(()) => self.interrupt_autopilot(world, s, "补给动作失败"),
        }
    }

    /// 睡觉自动航路：精力紧急时前往床铺执行睡觉动作，不经模型。
    /// 没有可用的床就中断，交回模型自己想办法。
    fn autopilot_sleep(&mut self, world: &mut World, s: &mut Session) -> bool {
        let Some(actor) = world.actor(&s.actor_id) else {
            return false;
        };
        let can_move = actor.needs.can_move();
        let Some(target) = observation::autopilot_sleep(world, &s.actor_id, actor) else {
            s.autopilot.active = false;
            return self.interrupt_autopilot(world, s, "没有可用的床");
        };
        s.autopilot.target_locale = Some(target.locale.clone());
        s.autopilot.target_prop = Some(target.prop_id.clone());
        s.autopilot.target_verb = Some(target.verb.clone());
        s.autopilot.target_need = Some("energy".into());
        if !target.here && !can_move {
            return self.autopilot_wait_help(world, s, "无法移动到床铺，等待救助");
        }
        let (call, label) = self.autopilot_target_call(world, s, &target);
        match self.run_autopilot_call(world, s, call, &label) {
            Ok(()) => true,
            Err(()) => self.interrupt_autopilot(world, s, "睡觉动作失败"),
        }
    }

    /// 自动航路的目标动作：就地执行，或先前往目的地。
    fn autopilot_target_call(
        &self,
        world: &World,
        s: &Session,
        target: &observation::AutopilotSupply,
    ) -> (ToolCall, String) {
        let call = if target.here {
            ToolCall {
                id: format!("autopilot-{}-{}", s.id, world.minutes() as u64),
                name: "run_actions".into(),
                arguments: json!({
                    "actions": [{
                        "intent": {"verb": target.verb},
                        "prop_id": target.prop_id
                    }]
                }),
            }
        } else {
            ToolCall {
                id: format!("autopilot-{}-{}", s.id, world.minutes() as u64),
                name: "run_actions".into(),
                arguments: json!({
                    "actions": [{
                        "intent": {"verb": "前往", "locale": target.locale}
                    }]
                }),
            }
        };
        let label = if target.here {
            format!("在 {} {}", target.locale, target.verb)
        } else {
            format!("前往 {}", target.locale)
        };
        (call, label)
    }

    fn interrupt_autopilot(&mut self, world: &World, s: &mut Session, reason: &str) -> bool {
        s.autopilot.active = false;
        s.autopilot.cooldown_until = Some(world.minutes() + 5.0);
        self.record(
            world,
            s,
            Trace::new("autopilot_interrupted", json!({"reason": reason})),
        );
        false
    }

    fn run_autopilot_call(
        &mut self,
        world: &mut World,
        s: &mut Session,
        call: ToolCall,
        label: &str,
    ) -> Result<(), ()> {
        s.messages.push(Message {
            role: Role::Assistant,
            content: String::new(),
            calls: vec![call.clone()],
            call_id: None,
        });
        s.autopilot.last_action = label.to_string();
        let outcome = {
            let documents = self.documents.entry(s.actor_id.clone()).or_default();
            let mut ctx = ToolContext {
                world,
                session: s,
                index: &mut self.index,
                documents,
                request: self.state.next_request.saturating_add(1),
                call_index: 0,
            };
            tools::execute(&mut ctx, &call)
        };
        let value = match outcome {
            Ok(ToolOutcome::Pending(pending)) => {
                s.pending.push(pending);
                None
            }
            Ok(ToolOutcome::Complete(value)) => Some(value),
            Err(_) => {
                s.messages.pop();
                return Err(());
            }
        };
        if let Some(value) = value {
            self.complete_tool(
                world,
                s,
                ToolResult {
                    call: &call,
                    value,
                    kind: RequestKind::Life,
                },
            );
        }
        self.record(
            world,
            s,
            Trace::new(
                "autopilot_action",
                json!({"call": call.name, "action": label}),
            ),
        );
        Ok(())
    }

    fn autopilot_wait_help(&mut self, world: &mut World, s: &mut Session, reason: &str) -> bool {
        let call = ToolCall {
            id: format!("autopilot-help-{}-{}", s.id, world.minutes() as u64),
            name: "wait_for".into(),
            arguments: json!({"minutes": 5, "reason": reason}),
        };
        if self.run_autopilot_call(world, s, call, "等待救助").is_err() {
            s.autopilot.active = false;
        }
        self.record(
            world,
            s,
            Trace::new("autopilot_critical_helpless", json!({"reason": reason})),
        );
        true
    }

    fn queue_autopilot_thought(&mut self, world: &World, s: &mut Session) {
        let actor = world.actor(&s.actor_id);
        let body = json!({
            "task": "只输出一句第一人称内心想法，最多 40 字，不执行动作。",
            "time": world.clock(),
            "character": {
                "name": actor.map_or_else(|| s.actor_id.clone(), |a| a.name.clone()),
                "instructions": s.instructions,
            },
            "completed_action": s.autopilot.last_action,
            "needs": actor.map(|a| a.needs.states()),
        });
        self.queue_growth_request(
            world,
            s,
            RequestKind::AutopilotThought,
            prompts::autopilot_thought_system(),
            body,
            Vec::new(),
        );
    }

    pub(super) fn settle_autopilot_thought(
        &mut self,
        world: &mut World,
        s: &mut Session,
        round: &super::response::RepliedRound,
        reply: Result<ModelReply, ModelError>,
    ) {
        let mut reply = match reply.and_then(|reply| {
            reply.validate()?;
            Ok(reply)
        }) {
            Ok(reply) => reply,
            Err(error) => {
                self.ledger_close(round.id, RequestStatus::Failed, error.to_string());
                self.record(
                    world,
                    s,
                    Trace::new(
                        "autopilot_thought_failed",
                        json!({"error": error.to_string()}),
                    )
                    .request(round.id),
                );
                return;
            }
        };
        let thought = reply.thought.trim().chars().take(40).collect::<String>();
        if thought.is_empty() {
            self.ledger_close(round.id, RequestStatus::Failed, "自动吃喝心声为空");
            self.record(
                world,
                s,
                Trace::new("autopilot_thought_failed", json!({"error": "空心声"}))
                    .request(round.id),
            );
            return;
        }
        let action = s.autopilot.last_action.clone();
        reply.thought = thought.clone();
        reply.calls.clear();
        s.push_autopilot_thought(AutopilotThoughtView {
            sim_minutes: world.minutes(),
            clock: world.clock(),
            thought: thought.clone(),
            action: action.clone(),
        });
        note_thought(world, &s.actor_id, RequestKind::AutopilotThought, &reply);
        self.ledger_close(round.id, RequestStatus::Adopted, "自动吃喝心声已记录");
        self.record(
            world,
            s,
            Trace::new(
                "autopilot_thought",
                json!({"thought": thought, "action": action}),
            )
            .request(round.id),
        );
    }
}

fn choose_need(
    water: f64,
    fullness: f64,
    critical: bool,
    water_on: bool,
    fullness_on: bool,
    emergency: f64,
) -> Option<Need> {
    let water_urgent = water_on && (critical || water <= emergency);
    let fullness_urgent = fullness_on && (critical || fullness <= emergency);
    match (water_urgent, fullness_urgent) {
        (true, true) if water <= fullness => Some(Need::Water),
        (true, true) => Some(Need::Fullness),
        (true, false) => Some(Need::Water),
        (false, true) => Some(Need::Fullness),
        _ => None,
    }
}

fn conflict_notice(world: &World, s: &Session, cursor: u64) -> bool {
    const WORDS: [&str; 6] = ["攻击", "殴打", "冲突", "打斗", "袭击", "抢夺"];
    world
        .actor(&s.actor_id)
        .into_iter()
        .flat_map(|actor| actor.journal.events_after(cursor))
        .filter(|event| event.kind == FactKind::Notice)
        .any(|event| WORDS.iter().any(|word| event.text.contains(word)))
}

fn other_survival_notice(world: &World, s: &Session, cursor: u64, self_name: &str) -> bool {
    const WORDS: [&str; 9] = [
        "受伤", "病", "中毒", "危险", "求救", "救命", "失温", "火灾", "倒塌",
    ];
    world
        .actor(&s.actor_id)
        .into_iter()
        .flat_map(|actor| actor.journal.events_after(cursor))
        .filter(|event| event.kind == FactKind::Notice)
        .any(|event| {
            !event.text.contains(self_name)
                && !event.text.contains('你')
                && WORDS.iter().any(|word| event.text.contains(word))
        })
}
