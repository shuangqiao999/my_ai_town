//! 生活轮次的请求组装与预算压缩。平时保持增量历史与稳定前缀。
use super::*;
use crate::context::{self, view};

/// 生活观察进上下文的字节上限；放不下时对半减，不低于下限。
const OBSERVATION_BYTES: usize = 16_000;
const OBSERVATION_BYTES_MIN: usize = 4_000;
/// 折叠线：估算超过额度里的 compact_at_tokens 与输入额度的这个比例（取小）就折叠。
const COMPACT_TRIGGER: (u64, u64) = (9, 10);
/// 折叠目标：折叠后降到折叠线的这个比例以下。留出约四轮的余量；留得多，几轮后就又要折叠，
/// 而每次折叠都让摘要之后的前缀重新计费。
const COMPACT_TARGET: (u64, u64) = (5, 8);
/// 新一次醒来时估算已超过折叠线的这个比例，就趁此折叠。
const EARLY_FOLD: (u64, u64) = (5, 6);

fn part(value: u64, (numerator, denominator): (u64, u64)) -> u64 {
    value * numerator / denominator
}

/// 一次生活请求的几条线（token）：可用输入额度、折叠线、折叠目标、醒来时提前折叠的线。
struct FoldLines {
    budget: u64,
    trigger: u64,
    target: u64,
    early: u64,
}
impl FoldLines {
    fn new(budget: u64, compact_at: u64) -> Self {
        let trigger = compact_at.min(part(budget, COMPACT_TRIGGER));
        Self {
            budget,
            trigger,
            target: part(trigger, COMPACT_TARGET),
            early: part(trigger, EARLY_FOLD),
        }
    }
}

/// 试组的一次生活请求：本轮 user 消息（连同 JSON 正文）、完整消息、前缀哈希、
/// 送出到的事件游标与估算 token。
struct Attempt {
    user: (Message, Value),
    messages: Vec<Message>,
    prefix_digest: u64,
    cursor: u64,
    estimated: u64,
}

/// 缩减过程的状态：是否在折叠、折叠时保留几轮原文、观察的字节上限。
struct Fitting {
    wake_start: bool,
    folding_at_wake: bool,
    compacting: bool,
    keep: usize,
    observation_bytes: usize,
}
impl Fitting {
    /// 上下文被服务商连续拒收达到次数时，一开始就全部折叠。
    fn new(s: &Session, keep_recent_rounds: usize) -> Self {
        let full_fold = s.input.rejections >= retry::CONTEXT_REJECTIONS_BEFORE_FULL_FOLD;
        Self {
            // 新一次醒来时已接近折叠线，就趁上一件事刚结束折叠，原文一轮不留，靠摘要、目标和观察接上：
            // 不打断正在做的事，折叠后重新计费的只有新摘要和本轮观察。
            wake_start: s.wake_calls() == 0 && !s.messages.is_empty(),
            folding_at_wake: false,
            compacting: full_fold,
            keep: if full_fold { 0 } else { keep_recent_rounds },
            observation_bytes: OBSERVATION_BYTES,
        }
    }
}

impl ResidentRuntime {
    pub(super) fn input_budget(&self, s: &Session) -> u64 {
        let configured = self.state.limits.input_budget();
        s.input.ceiling.unwrap_or(configured).min(configured)
    }

    pub(super) fn validate_instructions(
        &self,
        world: &World,
        actor: &str,
        instructions: &str,
        worldview: &str,
        world_behavior: protocol::WorldBehavior,
    ) -> Result<(), AgentError> {
        let mut candidate = Session::new(0, actor, instructions);
        candidate.worldview = worldview.into();
        candidate.world_behavior = world_behavior;
        let system = self.system_message(world, &mut candidate)?;
        let (raw, _) =
            observation::observe(world, actor, resident(world, actor)?.journal.cursor())?;
        let (current, _) = view::observation(&mut candidate, &raw, 8_000);
        let messages = [system, Message::text(Role::User, current.to_string())];
        let bytes = wire_bytes(&messages)
            + json!(tools::definitions(RequestKind::Life))
                .to_string()
                .len() as u64;
        if estimate_tokens(bytes, self.state.bytes_per_token)
            > self.state.limits.input_budget() * 3 / 4
        {
            return Err(AgentError::Instructions(
                "人设、核心规则与当前状态放不进模型窗口，请缩短设定或配置更大的模型窗口".into(),
            ));
        }
        Ok(())
    }

    /// 生活轮次的请求：先确定有界的新输入，再按实际预算归档完整轮次；必要时可归档全部旧轮次。
    /// 每次放不下就按 `shrink_context` 的顺序缩减一步再试。
    pub(super) fn fit_context(
        &mut self,
        world: &World,
        s: &mut Session,
        raw: &Value,
        tools_json: &str,
    ) -> Result<Draft, AgentError> {
        if !context::paired(&s.messages) {
            return Err(AgentError::Context(
                "会话存在未配对的工具调用，暂停请求".into(),
            ));
        }
        let system = self.system_message(world, s)?;
        let lines = FoldLines::new(self.input_budget(s), self.state.limits.compact_at_tokens);
        let mut fit = Fitting::new(s, self.state.limits.keep_recent_rounds);
        let tools_bytes = tools_json.len() as u64;
        loop {
            let attempt =
                self.attempt(world, s, raw, &system, tools_json, fit.observation_bytes)?;
            let estimated = attempt.estimated;
            if fit.wake_start && !fit.compacting && estimated > lines.early {
                fit.folding_at_wake = true;
                fit.compacting = true;
                fit.keep = 0;
            }
            fit.compacting |= estimated > lines.trigger;
            let goal = if fit.compacting {
                lines.target
            } else {
                lines.trigger
            };
            if estimated <= goal || (s.messages.is_empty() && estimated <= lines.budget) {
                self.record_context_budget(
                    world,
                    s,
                    ContextUsage {
                        kind: RequestKind::Life,
                        restart: None,
                        system_bytes: wire_bytes(std::slice::from_ref(&system)),
                        tools_bytes,
                        summary_bytes: s.folded.compacted.len() as u64,
                        history_bytes: wire_bytes(&s.messages),
                        current_bytes: wire_bytes(std::slice::from_ref(&attempt.user.0)),
                        estimated,
                        budget: lines.budget,
                        target: Some(lines.target),
                    },
                );
                return Ok(Draft {
                    sent_bytes: wire_bytes(&attempt.messages) + tools_bytes,
                    messages: attempt.messages,
                    estimated,
                    prefix_digest: attempt.prefix_digest,
                    seen: attempt.cursor,
                    user: Some(attempt.user),
                    chat: None,
                });
            }
            let fixed = wire_bytes(std::slice::from_ref(&system))
                + tools_bytes
                + context::summary_bytes_after_fold(s.folded.compacted.len())
                + wire_bytes(std::slice::from_ref(&attempt.user.0));
            let room = goal.saturating_sub(estimate_tokens(fixed, self.state.bytes_per_token));
            if !self.shrink_context(world, s, &mut fit, room, estimated)? {
                return Err(AgentError::Context(format!("最小必要上下文仍需约 {estimated} token，可用输入额度 {}；请检查模型窗口与居民设定，当前事务和原文已保留", lines.budget)));
            }
        }
    }

    /// 按当前的观察上限组一次请求并估算；前缀一变，上一次的精确计数作废。
    fn attempt(
        &mut self,
        world: &World,
        s: &mut Session,
        raw: &Value,
        system: &Message,
        tools_json: &str,
        observation_bytes: usize,
    ) -> Result<Attempt, AgentError> {
        let (observation, cursor) = view::observation(s, raw, observation_bytes);
        let user = self.user_message(world, s, &observation)?;
        let prefix_digest = digest(&[&system.content, tools_json, &s.folded.compacted]);
        if s.known_prefix()
            .is_some_and(|k| k.prefix_digest != prefix_digest)
        {
            s.forget_known_prefix();
        }
        let messages = context::clean::messages(&compose(system, s, &user.0));
        let tools_bytes = tools_json.len() as u64;
        let estimated = self.estimate_request(s, prefix_digest, tools_bytes, &messages);
        Ok(Attempt {
            user,
            messages,
            prefix_digest,
            cursor,
            estimated,
        })
    }

    /// 放不下时缩减一步，按顺序：折叠旧轮次（按剩余空间一次算出能留几轮）、少留一轮原文、
    /// 观察减半（不低于下限）、把累积摘要归档成来源。返回 false 表示已经无可再减。
    fn shrink_context(
        &mut self,
        world: &World,
        s: &mut Session,
        fit: &mut Fitting,
        room: u64,
        estimated: u64,
    ) -> Result<bool, AgentError> {
        if fit.keep > 0 {
            // 一次算出能保留的轮数，只折叠一次、只追加一段摘要；估算偏差由下一次循环兜底。
            let bytes = (room as f64 * self.state.bytes_per_token) as u64;
            fit.keep = context::rounds_within(&s.messages, fit.keep, bytes);
        }
        if context::compact(s, fit.keep).map_err(AgentError::Context)? {
            let event = if fit.keep == 0 && !fit.folding_at_wake {
                "context_rebuilt"
            } else {
                "compacted"
            };
            let data = json!({"compactions":s.folded.compactions,"kept_rounds":fit.keep,"at_wake_start":fit.folding_at_wake,"estimated_tokens":estimated,"input_budget":self.input_budget(s)});
            self.record(world, s, Trace::new(event, data));
            return Ok(true);
        }
        if fit.keep > 0 {
            fit.keep -= 1;
            return Ok(true);
        }
        if fit.observation_bytes > OBSERVATION_BYTES_MIN {
            fit.observation_bytes /= 2;
            return Ok(true);
        }
        // 摘要是历史的有损视图；当前事务来自内核和独立目标，不能用摘要替代。
        if !s.folded.compacted.is_empty() {
            let source = s.input.source(&json!(s.folded.compacted));
            s.input.summary_source = Some(source);
            s.folded.compacted.clear();
            s.forget_shown();
            self.record(
                world,
                s,
                Trace::new("context_summary_archived", json!({"context_source":source})),
            );
            return Ok(true);
        }
        Ok(false)
    }

    fn system_message(&self, world: &World, s: &mut Session) -> Result<Message, AgentError> {
        let mut map = observation::static_map(world, &s.actor_id)?;
        view::field(&mut s.input, &mut map, "known_places", 4_000);
        context::clean::clean(&mut map);
        let mut prompt = prompts::system_prompt(
            &s.instructions,
            &map.to_string(),
            self.state.limits.calls_per_wake,
        );
        if world.features().action_enforcement {
            prompt.push_str("\n\n");
            prompt.push_str(prompts::ACTION_ENFORCEMENT_RULE);
        }
        if world.features().growth_intent_goal {
            prompt.push_str("\n\n");
            prompt.push_str(prompts::INTENT_GOAL_RULE);
        }
        if world.features().goal_registration_guard {
            prompt.push_str("\n\n");
            prompt.push_str(prompts::GOAL_REGISTRATION_RULE);
        }
        if world.features().economy {
            prompt.push_str("\n\n");
            prompt.push_str(prompts::ECONOMY_SURVIVAL_RULE);
        }
        if world.features().speech_invitation_guard {
            prompt.push_str("\n\n");
            prompt.push_str(prompts::SPEECH_INVITATION_RULE);
        }
        if world.features().growth_pending_lessons {
            prompt.push_str("\n\n");
            prompt.push_str(prompts::PENDING_LESSON_RULE);
        }
        if world.features().growth_permission_guard {
            prompt.push_str("\n\n");
            prompt.push_str(prompts::PERMISSION_RULE);
        }
        if world.features().growth_last_seen {
            prompt.push_str("\n\n");
            prompt.push_str(prompts::LAST_SEEN_RULE);
        }
        if world.features().growth_calibration_feedback {
            prompt.push_str("\n\n");
            prompt.push_str(prompts::CALIBRATION_RULE);
        }
        if world.features().growth_lesson_injection {
            prompt.push_str("\n\n");
            prompt.push_str(prompts::MAIN_LESSON_RULE);
        }
        if world.features().strategy_layer {
            if let Some(brief) = crate::strategy::strategy_brief(world, &s.actor_id) {
                prompt.push_str("\n\n");
                prompt.push_str(prompts::STRATEGY_SECTION);
                prompt.push('\n');
                prompt.push_str(&brief);
            }
        }
        let world_rules = prompts::world_rules_block(&s.worldview, s.world_behavior);
        if !world_rules.is_empty() {
            prompt.push_str("\n\n");
            prompt.push_str(&world_rules);
        }
        Ok(Message::text(Role::System, prompt))
    }

    /// 本轮 user 消息：观察必带，慢变字段没变时省略；目标、记忆索引、自动记忆与
    /// 相关主题只在有变化或未展示过时附带。同时返回 JSON 正文，请求确定发出后据此登记已展示的内容。
    fn user_message(
        &mut self,
        world: &World,
        s: &mut Session,
        observation: &Value,
    ) -> Result<(Message, Value), AgentError> {
        s.note_situation(situation_digest(observation));
        if world.features().growth_last_seen {
            s.note_seen_people(world, observation, world.minutes());
        }
        let raw_observation = observation.clone();
        let mut body = serde_json::Map::new();
        let mut observation = omit_unchanged(s, &view::slim(observation));
        if world.features().survival_short_circuit {
            if let Some(actor) = world.actor(&s.actor_id) {
                if let Some(emergency) =
                    observation::survival_emergency(world, &s.actor_id, actor, &self.behavior_rules)
                {
                    observation["survival_emergency"] = emergency;
                }
            }
        }
        if world.features().survival_autopilot_eat_drink && s.autopilot.active {
            observation["autopilot_active"] = json!(true);
        }
        if world.features().survival_threats_observation && s.autopilot.active {
            if let Some(actor) = world.actor(&s.actor_id) {
                if let Some(block) =
                    observation::survival_threats_block(world, &s.actor_id, actor, true)
                {
                    observation["survival_threats_block"] = json!(block);
                }
            }
        }
        body.insert("observation".into(), observation.clone());
        if let Some(context) = world.weather_context(&s.actor_id) {
            let current = context.weather.kind;
            if let Some(previous) = s.last_weather {
                if previous != current {
                    body.insert(
                        "environment_change".into(),
                        json!({
                            "from": previous.label(),
                            "to": current.label(),
                            "hint": "天气变了，先判断原计划是否继续；小雨或降温时降低远距离户外社交优先级，必要时改室内、缩短或延后。"
                        }),
                    );
                }
            }
            s.last_weather = Some(current);
        }
        if world.features().strategy_layer {
            if let Some(duty) = world.game_mode_required_now(&s.actor_id) {
                body.insert(
                    "mode_duty".into(),
                    json!({"must": duty, "hint": prompts::MODE_DUTY_HINT}),
                );
            }
        }
        if world.features().growth_intent_goal || world.features().goal_registration_guard {
            let hints = intent_hints(world, s);
            if !hints.is_empty() {
                let strong = hints.iter().any(|hint| hint["confidence"] == "high");
                let idle_rounds = exploration_idle_rounds(
                    self.behavior_rules.force_goal_after_idle_rounds,
                    s.personality,
                    world.features().growth_calibration_feedback,
                );
                if world.features().goal_registration_guard
                    && strong
                    && s.behavior.goal_intent_rounds >= idle_rounds
                {
                    body.insert(
                        "goal_enforcement".into(),
                        json!({
                            "message": format!(
                                "你已经连续 {} 轮表达了意图但没有登记目标。这一轮你必须调用 set_goal（可以和 run_actions 放在同一个 calls 里），否则后续行动不会被追踪。",
                                s.behavior.goal_intent_rounds
                            ),
                            "intent_without_goal": hints
                        }),
                    );
                } else {
                    body.insert("intent_without_goal".into(), json!(hints));
                }
            }
        }
        if let Some(reminder) = &s.streaks.nudge {
            body.insert("reminder".into(), json!(reminder));
        }
        if let Some(replan) = &s.replan_note {
            body.insert("replan".into(), json!(replan));
        }
        if world.features().action_enforcement {
            if let Some(message) = s.behavior.action_reminder(&self.behavior_rules) {
                body.insert("action_enforcement".into(), json!({"message":message}));
            }
            if let Some(message) = s.behavior.repeated_reminder(&self.behavior_rules) {
                body.insert("thought_loop".into(), json!({"message":message}));
            }
            if let Some(message) = s.behavior.lookup_loop_reminder(&self.behavior_rules) {
                body.insert(
                    "stuck_guard".into(),
                    json!({"message": message, "rounds": s.behavior.same_place_lookup_rounds}),
                );
            }
        }
        if world.features().speech_invitation_guard && s.behavior.speech_guard_rounds > 0 {
            body.insert(
                "speech_guard".into(),
                json!({
                    "message": "你输出了台词但没调用 offer_invitation。台词不会自动传递。这一轮请调用 offer_invitation，message 字段填你要说的话。"
                }),
            );
        }
        if world.features().survival_short_circuit && s.behavior.survival_priority_rounds > 0 {
            body.insert(
                "survival_priority".into(),
                json!({
                    "message": "上次因为犹豫或等待错过了生存窗口。接下来几轮先处理水分、饱腹和健康，再考虑目标、社交和教训。",
                    "rounds_left": s.behavior.survival_priority_rounds
                }),
            );
        }
        if world.features().actions_core {
            body.insert(
                "available_actions".into(),
                json!(crate::action_pool::available_actions(
                    &observation,
                    &s.world_behavior
                )),
            );
        }
        if let Some(source) = s.input.summary_source {
            body.insert("earlier_summary".into(), json!({"context_source":source}));
        }
        if !s.pending.is_empty() {
            // 已报告仍在执行的动作允许接收邀请；重建后仍须知道它尚未完成。
            // 调用编号和动作组编号只给程序配对回执，不写进题面。
            let pending: Vec<_> = s
                .pending
                .iter()
                .map(|p| match p {
                    crate::session::PendingTool::Actions { .. } => json!({"kind":"actions"}),
                    crate::session::PendingTool::Interaction { interaction_id, .. } => {
                        json!({"kind":"interaction","interaction_id":interaction_id})
                    }
                    crate::session::PendingTool::Wait { until, .. } => {
                        json!({"kind":"wait","until":until})
                    }
                })
                .collect();
            body.insert("pending_operations".into(), json!(pending));
        }
        let goals = json!(s.context_goals());
        if digest(&[&goals.to_string()]) != s.shown.sent_goals_digest {
            body.insert("goals".into(), view::goals(s));
        }
        body.insert("personality".into(), json!(s.personality));
        body.insert("self_model".into(), json!(s.self_model));
        if world.features().growth_pending_lessons {
            let pending: Vec<_> = s
                .pending_lessons
                .iter()
                .map(|lesson| {
                    json!({
                        "text": lesson.text,
                        "since": kernel::clock_string(lesson.created_at),
                        "repeated": lesson.repeated,
                        "hint": if lesson.repeated > 1 {
                            "这条教训已经重复出现，但还没在行为中体现；相关时优先执行它"
                        } else {
                            "这条教训还没在行为中体现；相关时优先执行它"
                        }
                    })
                })
                .collect();
            if !pending.is_empty() {
                body.insert("pending_lessons".into(), json!(pending));
            }
        }
        if world.features().growth_calibration_feedback {
            if let Some(record) = s.calibration_records.last() {
                body.insert(
                    "recent_calibration".into(),
                    json!({
                        "summary": record.summary,
                        "adjustments": record.adjustments,
                        "applied_since": record.clock,
                        "rounds_since": s.calibration_rounds,
                        "hint": if s.calibration_rounds > 3 {
                            "校准后已经过多轮，但对应行为还没有明显体现；相关时优先执行校准方向"
                        } else {
                            "这是最近一次校准的方向，当前情境相关时参考"
                        }
                    }),
                );
            }
        }
        if world.features().growth_last_seen {
            let here: std::collections::BTreeSet<&str> = observation["people_here"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|person| person["id"].as_str())
                .collect();
            let seen: Vec<_> = s
                .last_seen
                .iter()
                .filter(|(id, _)| !here.contains(id.as_str()))
                .map(|(id, seen)| {
                    let staleness = (world.minutes() - seen.at).max(0.0);
                    let staleness_limit = super::action_reflection::last_seen_limit(
                        self.growth_rules.last_seen_staleness_minutes,
                        s.personality,
                        world.features().growth_calibration_feedback,
                    );
                    json!({
                        "id": id,
                        "name": seen.name,
                        "last_seen_at": kernel::clock_string(seen.at),
                        "last_seen_where": world.topo.locale_name(&seen.locale),
                        "staleness_minutes": staleness,
                        "status": if staleness > staleness_limit {
                            "信息可能过时"
                        } else {
                            "已离开，去向未知"
                        }
                    })
                })
                .collect();
            if !seen.is_empty() {
                body.insert("people_last_seen".into(), json!(seen));
            }
        }
        let lessons = super::action_reflection::consolidated_lessons(s);
        if !lessons.is_empty() {
            body.insert("lessons".into(), json!(lessons));
        }
        // 记下本轮真正注入主循环的教训，事后评估据此判断注入是否被用到。
        // structured 借用了 s，先收进 owned 的 id 列表并在块内释放，再写回 s。
        let injected_ids = if world.features().growth_lesson_injection {
            let structured = s.lessons_for_context(
                &raw_observation,
                6,
                crate::session::LessonContextKind::Main,
                world.game_mode(),
            );
            let ids: Vec<String> = structured.iter().map(|l| l.lesson_id.clone()).collect();
            if !structured.is_empty() {
                body.insert(
                    "structured_lessons".into(),
                    json!(structured.into_iter().cloned().collect::<Vec<_>>()),
                );
            }
            ids
        } else {
            Vec::new()
        };
        s.injected_lesson_ids = injected_ids;
        if let Some(adjustment) = &s.pending_goal_adjustment {
            body.insert("goal_adjustment".into(), json!(adjustment));
        }
        if let Some(reflection) = &s.last_action_reflection {
            body.insert(
                "last_reflection".into(),
                json!({
                    "internal_thought": reflection.internal_thought,
                    "goal_alignment": reflection.goal_alignment,
                    "risk": reflection.risk,
                    "risk_note": reflection.risk_note,
                    "reason": reflection.reason,
                    "memory_note": reflection.memory_note,
                    "expected_cost": reflection.expected_cost,
                    "uncertainty": reflection.uncertainty,
                    "counterfactual": reflection.counterfactual,
                    "second_best": reflection.second_best,
                }),
            );
        }
        let social_targets: Vec<String> = observation["people_here"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|person| person["id"].as_str().map(str::to_owned))
            .collect();
        let mental = s.mental_models_for(&social_targets, 6);
        if !mental.is_empty() {
            body.insert("mental_models".into(), json!(mental));
        }
        let focus = relevance::Focus::of_observation(s, &observation);
        let memories = self.context_memories(s, &focus)?;
        if !memories.is_empty() {
            body.insert("recent_memories".into(), json!(memories));
        }
        let mut files = serde_json::Map::new();
        if s.shown.sent_notebook_revision != Some(s.notebook.revision) {
            let docs = self.docs(world, s);
            files.insert("index".into(), json!(docs.get("INDEX.md")));
            files.insert("self".into(), json!(docs.get("self.md")));
        }
        let related = relevance::related_notes(world, s, &focus, true);
        if !related.is_empty() {
            files.insert("related".into(), json!(related));
        }
        if !files.is_empty() {
            body.insert("memory_files".into(), Value::Object(files));
        }
        let mut body = Value::Object(body);
        for key in ["recent_memories", "memory_files"] {
            view::field(&mut s.input, &mut body, key, 4_000);
        }
        Ok((Message::text(Role::User, body.to_string()), body))
    }

    /// 有精确前缀时只估算新增部分；否则整个请求按系数估算。
    /// 请求消息排列为 system、累积摘要、会话历史、本轮 user；前缀覆盖到历史的前若干条。
    fn estimate_request(
        &self,
        s: &Session,
        prefix_digest: u64,
        tools_bytes: u64,
        messages: &[Message],
    ) -> u64 {
        let ratio = self.state.bytes_per_token;
        if let Some(known) = s.known_prefix() {
            let head = messages.len().saturating_sub(s.messages.len() + 1);
            if known.prefix_digest == prefix_digest && known.messages <= s.messages.len() {
                let tail = &messages[head + known.messages..];
                return known.tokens + estimate_tokens(wire_bytes(tail), ratio);
            }
        }
        estimate_tokens(wire_bytes(messages) + tools_bytes, ratio)
    }
}

/// 失败计数只跟处境走：地点、眼前道具、背包、人物、补给提示或事件变了，就重新开始。
pub(super) fn intent_hints(world: &World, s: &Session) -> Vec<Value> {
    let Some(actor) = world.actor(&s.actor_id) else {
        return vec![];
    };
    let mut hints = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    if let Some(reflection) = &s.last_action_reflection {
        if reflection.should_register_goal && !reflection.suggested_goal.trim().is_empty() {
            push_intent_hint(
                world,
                s,
                &mut hints,
                &mut seen,
                &reflection.suggested_goal,
                "high",
                &reflection.clock,
            );
        }
        push_text_intents(
            world,
            s,
            &mut hints,
            &mut seen,
            &reflection.internal_thought,
        );
    }
    if let Some(thought) = &actor.journal.thought {
        push_text_intents(world, s, &mut hints, &mut seen, &thought.text);
    }
    for event in actor
        .journal
        .events
        .iter()
        .rev()
        .filter(|event| event.kind == protocol::FactKind::Speech)
        .take(3)
    {
        push_text_intents(world, s, &mut hints, &mut seen, &event.text);
    }
    if let Some(adjustment) = &s.pending_goal_adjustment {
        for goal in &adjustment.suggested_long_term_goals {
            push_intent_hint(
                world,
                s,
                &mut hints,
                &mut seen,
                goal,
                "high",
                &world.clock(),
            );
        }
    }
    hints.truncate(3);
    hints
}

fn push_text_intents(
    world: &World,
    s: &Session,
    hints: &mut Vec<Value>,
    seen: &mut std::collections::BTreeSet<String>,
    text: &str,
) {
    if let Some((intent, confidence)) = extract_intent(text) {
        push_intent_hint(world, s, hints, seen, &intent, confidence, &world.clock());
    }
}

fn push_intent_hint(
    world: &World,
    s: &Session,
    hints: &mut Vec<Value>,
    seen: &mut std::collections::BTreeSet<String>,
    intent: &str,
    confidence: &str,
    detected_at: &str,
) {
    let intent = intent.trim().chars().take(40).collect::<String>();
    if intent.chars().count() < 2 || hints.len() >= 3 || !seen.insert(intent.clone()) {
        return;
    }
    let place = world
        .topo
        .places
        .iter()
        .find(|place| intent.contains(&place.name) || intent.contains(&place.locale));
    let verb = place.and_then(|place| {
        world
            .affordances
            .options(&place.locale)
            .iter()
            .find(|spot| intent.contains(&spot.verb))
            .map(|spot| spot.verb.clone())
    });
    let condition = place
        .zip(verb)
        .map(|(place, verb)| json!({"kind":"action","verb":verb,"locale":place.locale}));
    let covered = s
        .goals
        .values()
        .filter(|goal| goal.status.is_open())
        .any(|goal| {
            condition.as_ref().is_some_and(|condition| {
                matches!(
                    &goal.condition,
                    crate::session::GoalCondition::Action { verb, locale }
                        if condition["verb"].as_str() == Some(verb.as_str())
                            && condition["locale"].as_str() == Some(locale.as_str())
                )
            }) || goal.title.contains(&intent)
                || goal.commitment.contains(&intent)
                || goal.next_steps.iter().any(|step| step.contains(&intent))
        });
    if covered {
        return;
    }
    let mut hint = json!({
        "intent": intent,
        "confidence": confidence,
        "detected_at": detected_at
    });
    if let Some(condition) = condition {
        hint["suggested_goal"] = json!({
            "title": hint["intent"],
            "condition": condition
        });
    }
    hints.push(hint);
}

fn extract_intent(text: &str) -> Option<(String, &'static str)> {
    const STRONG: [&str; 10] = [
        "我要",
        "我想",
        "我打算",
        "我准备",
        "我得",
        "我应该",
        "需要去",
        "打算去",
        "得去",
        "该去",
    ];
    const WEAK: [&str; 10] = [
        "去看看",
        "去看",
        "去找",
        "去问",
        "去喝",
        "去公告栏",
        "找人搭话",
        "去镇公所",
        "去咖啡馆",
        "去市集",
    ];
    const EXCLUDE: [&str; 5] = ["看到", "看法", "听说", "好像", "可能"];
    for sentence in text.split(['。', '；', '\n', '，', ';', '！', '!', '？', '?']) {
        if EXCLUDE.iter().any(|word| sentence.contains(word)) {
            continue;
        }
        for marker in STRONG {
            if let Some(start) = sentence.find(marker) {
                let rest = sentence[start + marker.len()..].trim();
                if rest.chars().count() >= 2 {
                    return Some((rest.chars().take(40).collect(), "high"));
                }
            }
        }
        for marker in WEAK {
            if let Some(start) = sentence.find(marker) {
                let rest = sentence[start..].trim();
                if rest.chars().count() >= 2 {
                    return Some((rest.chars().take(40).collect(), "low"));
                }
            }
        }
    }
    None
}

/// 空闲时强制登记目标要等几轮：探索倾向越高越快催，越低越宽。默认 0.5 时等于原配置。
fn exploration_idle_rounds(
    base: u32,
    personality: protocol::PersonalityView,
    feedback: bool,
) -> u32 {
    if !feedback {
        return base;
    }
    let scaled = (base as f64 * (1.5 - personality.exploration)).round();
    (scaled as i64).clamp(1, 6) as u32
}

fn situation_digest(observation: &Value) -> u64 {
    let parts: Vec<String> = [
        "locale",
        "current",
        "visible_props",
        "inventory",
        "people_here",
        "perception",
        "nearby_sounds",
        "social_offers",
        "alliances",
        "promises",
        "environment_state",
        "survival_hints",
        "treatment_hints",
        "event_cursor",
    ]
    .into_iter()
    .map(|key| observation[key].to_string())
    .collect();
    let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
    digest(&refs)
}

/// 慢变字段和本次会话上次发送时相同就省略；来源字段一起省略，和交谈轮次一样只报变化。
fn omit_unchanged(s: &Session, observation: &Value) -> Value {
    let mut view = observation.clone();
    for key in super::SLOW_OBSERVATION_FIELDS {
        let unchanged = s.shown.observation_digests.get(key)
            == Some(&super::observation_field_digest(observation, key));
        if let (true, Some(object)) = (unchanged, view.as_object_mut()) {
            object.remove(key);
            object.remove(&format!("{key}_source"));
        }
    }
    view
}

#[cfg(test)]
mod tests {
    use super::extract_intent;

    #[test]
    fn exploration_scales_idle_goal_rounds() {
        let mut p = protocol::PersonalityView::default();
        assert_eq!(super::exploration_idle_rounds(2, p, true), 2);
        assert_eq!(super::exploration_idle_rounds(2, p, false), 2);
        p.exploration = 1.0;
        assert_eq!(super::exploration_idle_rounds(2, p, true), 1);
        p.exploration = 0.0;
        assert_eq!(super::exploration_idle_rounds(2, p, true), 3);
    }

    #[test]
    fn strong_and_weak_intents_are_distinguished() {
        assert_eq!(
            extract_intent("我要去公告栏"),
            Some(("去公告栏".into(), "high"))
        );
        assert_eq!(
            extract_intent("去公告栏看看"),
            Some(("去公告栏看看".into(), "low"))
        );
        assert_eq!(extract_intent("看到公告栏"), None);
        assert_eq!(extract_intent("听说咖啡店不错"), None);
    }
}
