//! 生活动作提交前的自省：命中后先发一次只读请求，确认或修正草案，再真正执行。
use super::{ResidentRuntime, Trace, RESERVE_MARGIN_PERCENT};
use crate::{
    action_reflection::{self, ActionReflectionReply, TOOL},
    completion::ModelError,
    context,
    conversation::{estimate_tokens, wire_bytes, Message, ModelReply, Role, ToolCall},
    observation, prompts,
    session::{RequestStamp, Session},
    tools,
};
use kernel::World;
use protocol::{ActionReflectionView, RequestKind};
use serde_json::{json, Value};

/// 修正必须明显更可信；门槛随角色对自身反思的信任度浮动。
fn confidence_min(reflection_confidence: f64) -> f64 {
    (0.40 + 0.30 * reflection_confidence).clamp(0.35, 0.70)
}

/// 谨慎度高于阀门时，高风险草案必须给出生存/资源/目标/关系动机或中高目标合理性，
/// 否则不放行。默认谨慎度 0.5 不触发，保持原行为。
fn caution_blocks(caution: f64, reflection: &crate::action_reflection::ReflectionPart) -> bool {
    const CAUTION_GATE: f64 = 0.65;
    if caution <= CAUTION_GATE || reflection.risk != protocol::ReflectionRisk::High {
        return false;
    }
    let motive_ok = matches!(
        reflection.motive.as_str(),
        "survival" | "resource" | "goal" | "relationship"
    );
    let target_ok = matches!(reflection.target_justification.as_str(), "high" | "medium");
    !(motive_ok || target_ok)
}

#[derive(Debug, Clone, Copy, Default)]
struct DraftCategories {
    conflict: bool,
    property: bool,
    insult: bool,
    deception: bool,
}

fn action_category(id: &str, verb: &str) -> DraftCategories {
    let mut categories = DraftCategories::default();
    match id {
        "push" | "strike" | "threaten" | "feint" | "provoke" | "challenge" | "extort" => {
            categories.conflict = true
        }
        "snatch" | "rob" | "steal" | "loot" => {
            categories.property = true;
            if id == "rob" {
                categories.conflict = true;
            }
        }
        "insult" => categories.insult = true,
        "deceive" | "manipulate" | "spread_rumor" | "betray" | "bribe" => {
            categories.deception = true
        }
        _ => {}
    }
    if id.is_empty() {
        if verb.contains("推搡")
            || verb.contains("殴打")
            || verb.contains("袭击")
            || verb.contains("威胁")
            || verb.contains("挑战")
            || verb.contains("挑衅")
            || verb.contains("勒索")
        {
            categories.conflict = true;
        }
        if verb.contains("抢") || verb.contains("偷") || verb.contains("搜身") {
            categories.property = true;
            if verb == "抢" {
                categories.conflict = true;
            }
        }
        if verb.contains("辱骂") {
            categories.insult = true;
        }
        if verb.contains("欺骗") || verb.contains("挑拨") || verb.contains("背叛") {
            categories.deception = true;
        }
    }
    categories
}

fn calls_categories(calls: &[ToolCall]) -> DraftCategories {
    let mut all = DraftCategories::default();
    for call in calls {
        match call.name.as_str() {
            "run_actions" => {
                for action in call.arguments["actions"].as_array().into_iter().flatten() {
                    let id = action["action_id"].as_str().unwrap_or_default();
                    let verb = action["intent"]["verb"].as_str().unwrap_or_default();
                    let categories = action_category(id, verb);
                    all.conflict |= categories.conflict;
                    all.property |= categories.property;
                    all.insult |= categories.insult;
                    all.deception |= categories.deception;
                }
            }
            "mode_action" => {}
            name => {
                let id = if name == "insult"
                    || name == "provoke"
                    || name == "challenge"
                    || name == "extort"
                    || name == "manipulate"
                {
                    name
                } else {
                    ""
                };
                let categories = action_category(id, "");
                all.conflict |= categories.conflict;
                all.property |= categories.property;
                all.insult |= categories.insult;
                all.deception |= categories.deception;
            }
        }
    }
    all
}

fn worldview_permits_conflict(behavior: &protocol::WorldBehavior, calls: &[ToolCall]) -> bool {
    let categories = calls_categories(calls);
    (categories.conflict && behavior.conflict_actively_allowed())
        || (categories.property && behavior.property_actively_allowed())
        || (categories.insult && behavior.insult_actively_allowed())
        || (categories.deception && behavior.deception_actively_allowed())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum EnvironmentRisk {
    Mild,
    Moderate,
    Severe,
}

impl EnvironmentRisk {
    fn label(self) -> &'static str {
        match self {
            Self::Mild => "mild",
            Self::Moderate => "moderate",
            Self::Severe => "severe",
        }
    }
}

#[derive(Debug, Clone)]
struct RiskFactor {
    text: String,
    severity: EnvironmentRisk,
}

/// 把天气、露天和饥渴/疲劳等环境状态整理成可审计的风险因子。
fn environment_risk_factors(world: &World, actor: &str) -> Vec<RiskFactor> {
    let mut factors = Vec::new();
    if let Some(context) = world.weather_context(actor) {
        if context.exposure == protocol::Exposure::Outdoor {
            let (severity, text) = match context.weather.kind {
                protocol::WeatherKind::LightRain => {
                    (EnvironmentRisk::Mild, "小雨（露天）".to_string())
                }
                protocol::WeatherKind::Rain | protocol::WeatherKind::Snow => (
                    EnvironmentRisk::Moderate,
                    format!("{}（露天）", context.weather.kind.label()),
                ),
                protocol::WeatherKind::HeavyRain | protocol::WeatherKind::Thunderstorm => (
                    EnvironmentRisk::Severe,
                    format!("{}（露天）", context.weather.kind.label()),
                ),
                protocol::WeatherKind::Clear | protocol::WeatherKind::Overcast => {
                    (EnvironmentRisk::Mild, String::new())
                }
            };
            if !text.is_empty() {
                factors.push(RiskFactor { text, severity });
            }
        }
    }
    if let Some(actor) = world.actor(actor) {
        for state in actor.needs.states() {
            let severity = match state.band {
                protocol::NeedBand::Collapse => Some(EnvironmentRisk::Severe),
                protocol::NeedBand::Urgent => Some(EnvironmentRisk::Moderate),
                protocol::NeedBand::Mild | protocol::NeedBand::Steady => None,
            };
            if let Some(severity) = severity {
                if !matches!(state.kind, protocol::Need::Health)
                    || state.band == protocol::NeedBand::Collapse
                {
                    factors.push(RiskFactor {
                        text: format!("{}：{}", state.need, state.value),
                        severity,
                    });
                }
            }
        }
    }
    factors
}

fn draft_exposes_outdoors(pending: &PendingActionReflection, outdoors_now: bool) -> bool {
    pending
        .draft
        .calls
        .iter()
        .any(|call| match call.name.as_str() {
            "run_actions" => call
                .arguments
                .get("actions")
                .and_then(Value::as_array)
                .is_some_and(|actions| {
                    actions.iter().any(|action| {
                        let intent = &action["intent"];
                        let verb = intent["verb"].as_str().unwrap_or_default();
                        let locale = intent["locale"]
                            .as_str()
                            .is_some_and(|id| !id.trim().is_empty());
                        let moving = verb.contains("前往")
                            || verb.contains("去")
                            || verb.contains("离开")
                            || locale;
                        let staying = outdoors_now
                            && (verb.contains("停留")
                                || intent["duration_minutes"]
                                    .as_f64()
                                    .is_some_and(|minutes| minutes > 0.0));
                        moving || staying
                    })
                }),
            "offer_invitation" | "reply_invitation" | "interact" => outdoors_now,
            _ => false,
        })
}

fn reflection_risk_rank(risk: protocol::ReflectionRisk) -> u8 {
    match risk {
        protocol::ReflectionRisk::None => 0,
        protocol::ReflectionRisk::Low => 1,
        protocol::ReflectionRisk::Medium => 2,
        protocol::ReflectionRisk::High => 3,
    }
}

/// 返回当前环境要求的最低反思风险；Mild 因子默认只提示，高谨慎度才进入门控。
fn required_environment_risk(
    factors: &[RiskFactor],
    caution: f64,
) -> Option<protocol::ReflectionRisk> {
    let max = factors.iter().map(|factor| factor.severity).max()?;
    let high_caution = caution > 0.65;
    if max < EnvironmentRisk::Moderate && !high_caution {
        return None;
    }
    Some(match (max, high_caution) {
        (EnvironmentRisk::Severe, _) => protocol::ReflectionRisk::High,
        (EnvironmentRisk::Moderate, true) => protocol::ReflectionRisk::High,
        (EnvironmentRisk::Moderate, false) => protocol::ReflectionRisk::Medium,
        (EnvironmentRisk::Mild, _) => protocol::ReflectionRisk::Medium,
    })
}

fn environment_required_for_draft(
    world: &World,
    actor: &str,
    pending: &PendingActionReflection,
    reflection: &crate::action_reflection::ReflectionPart,
    caution: f64,
) -> Option<protocol::ReflectionRisk> {
    if reflection.correction_needed || reflection.motive == "survival" {
        return None;
    }
    let outdoors = world
        .weather_context(actor)
        .is_some_and(|context| context.exposure == protocol::Exposure::Outdoor);
    if !draft_exposes_outdoors(pending, outdoors) {
        return None;
    }
    let factors = environment_risk_factors(world, actor);
    required_environment_risk(&factors, caution)
}

/// 环境风险重评仍未通过时的保守动作：优先前往最近的室内替代点，否则暂缓等待。
fn environment_block_calls(
    alternatives: &[protocol::IndoorAlternative],
    reflection_id: u64,
) -> Vec<ToolCall> {
    if let Some(place) = alternatives
        .iter()
        .min_by(|a, b| a.minutes.total_cmp(&b.minutes))
    {
        vec![ToolCall {
            id: format!("ar{reflection_id}_indoor"),
            name: "run_actions".into(),
            arguments: json!({"actions":[{"intent":{"verb":"前往","locale": place.locale}}]}),
        }]
    } else {
        vec![ToolCall {
            id: format!("ar{reflection_id}_blocked_wait"),
            name: "wait_for".into(),
            arguments: json!({"minutes":10,"reason":"环境风险未通过复评，暂缓行动"}),
        }]
    }
}

fn caution_block_calls(reflection_id: u64) -> Vec<ToolCall> {
    vec![ToolCall {
        id: format!("ar{reflection_id}_caution_wait"),
        name: "wait_for".into(),
        arguments: json!({"minutes":10,"reason":"高风险草案缺少充分动机，暂缓行动"}),
    }]
}

/// 最后已知位置的过时门槛：社交主动性越高，越快把旧位置当成过时去重新找人。
/// 默认 0.5 时系数为 1，保持原阈值。
pub(super) fn last_seen_limit(
    base: f64,
    personality: protocol::PersonalityView,
    feedback: bool,
) -> f64 {
    if feedback {
        base * (1.5 - personality.social_initiative)
    } else {
        base
    }
}

pub(super) struct PendingActionReflection {
    pub(super) draft: ModelReply,
    pub(super) original_stamp: RequestStamp,
    /// 草案中真正会改变世界的调用位置；前后查询类调用原样保留。
    reviewable: Vec<usize>,
    /// 这次自省属于生活轮次还是交谈轮次。
    pub(super) kind: RequestKind,
    /// 发请求时看到的生存威胁；重试和事后判断用同一份。
    pub(super) survival_threats: Option<protocol::SurvivalThreatsView>,
    /// severe 威胁被忽略后已经追加过一次提示。
    pub(super) survival_retried: bool,
    /// 环境风险未显式评估后已经追加过一次复评。
    pub(super) environment_retried: bool,
    /// 起草时和行动前的身体值，供 Post 判断生存恶化。
    pub(super) needs_before: Option<super::growth::NeedSnapshot>,
    /// 这次请求真正注入过的教训快照；引用只认这份名单，未列出的引用丢弃。
    offered_lessons: std::collections::BTreeMap<String, protocol::LessonView>,
    /// 本次观察下条件明确命中的教训（且确实注入过），供事后判断“该用未用”。
    pub(super) applicable_lessons: Vec<String>,
    /// 起草时的世界行为倾向；高风险门控与风险基线按它判断。
    pub(super) world_behavior: protocol::WorldBehavior,
}

pub(super) enum Resolution {
    Accepted {
        view: ActionReflectionView,
        calls: Vec<ToolCall>,
        thought: String,
    },
    Fallback {
        view: Option<ActionReflectionView>,
        calls: Vec<ToolCall>,
        thought: String,
    },
    RetrySurvival,
    RetryEnvironment,
    Blocked {
        view: ActionReflectionView,
        calls: Vec<ToolCall>,
        thought: String,
        reason: &'static str,
    },
}

impl ResidentRuntime {
    /// 草案命中后登记一次自省请求；返回 false 时调用方照常执行原草案。
    pub(super) fn begin_action_reflection(
        &mut self,
        world: &World,
        s: &mut Session,
        original_stamp: &RequestStamp,
        request_id: u64,
        reply: &ModelReply,
        chat: bool,
    ) -> bool {
        self.begin_action_reflection_with(
            world,
            s,
            original_stamp,
            request_id,
            reply,
            chat,
            false,
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn begin_action_reflection_with(
        &mut self,
        world: &World,
        s: &mut Session,
        original_stamp: &RequestStamp,
        request_id: u64,
        reply: &ModelReply,
        chat: bool,
        survival_retried: bool,
        environment_retried: bool,
    ) -> bool {
        if !s.action_reflection || s.in_flight.is_some() {
            return false;
        }
        let needs_before = super::growth::NeedSnapshot::of(world, &s.actor_id);
        let legal = if chat {
            tools::chat_action_reflection_definitions()
        } else {
            tools::action_reflection_definitions(world, &s.actor_id)
        };
        let legal_ids: Vec<&str> = legal
            .iter()
            .filter_map(|a| a["action_id"].as_str())
            .collect();
        let reviewable: Vec<usize> = reply
            .calls
            .iter()
            .enumerate()
            .filter(|(_, call)| call.name != "wait_for" && legal_ids.contains(&call.name.as_str()))
            .map(|(index, _)| index)
            .collect();
        if reviewable.is_empty() {
            return false;
        }
        let (raw, cursor) = match observation::observe(world, &s.actor_id, s.cursors.acknowledged) {
            Ok(value) => value,
            Err(error) => {
                self.record(
                    world,
                    s,
                    Trace::new(
                        "action_reflection_skipped",
                        json!({"error":error.to_string()}),
                    )
                    .request(request_id),
                );
                return false;
            }
        };
        let (mut observation, _) = context::view::observation(s, &raw, 32_000);
        let survival_emergency = if world.features().survival_short_circuit {
            world.actor(&s.actor_id).and_then(|actor| {
                crate::observation::survival_emergency(
                    world,
                    &s.actor_id,
                    actor,
                    &self.behavior_rules,
                )
            })
        } else {
            None
        };
        if let Some(emergency) = &survival_emergency {
            observation["survival_emergency"] = emergency.clone();
        }
        let survival_threats = if world.features().survival_threats_observation {
            world.actor(&s.actor_id).and_then(|actor| {
                crate::observation::survival_threats_block(
                    world,
                    &s.actor_id,
                    actor,
                    s.autopilot.active,
                )
            })
        } else {
            None
        };
        if let Some(block) = &survival_threats {
            observation["survival_threats_block"] = json!(block);
        }
        let severe_threat = survival_threats
            .as_ref()
            .is_some_and(|block| block.has_threat(protocol::SurvivalThreatSeverity::Severe));
        let survival_priority_mode = world.features().survival_short_circuit
            && (survival_emergency.is_some() || severe_threat);
        let goals = context::view::goals(s);
        let memories = reflection_memories(s);
        let draft_calls: Vec<Value> = reviewable
            .iter()
            .filter_map(|index| reply.calls.get(*index))
            .map(|call| json!({"name":call.name,"arguments":call.arguments}))
            .collect();
        let draft_categories = calls_categories(
            &reviewable
                .iter()
                .filter_map(|index| reply.calls.get(*index).cloned())
                .collect::<Vec<_>>(),
        );
        let kept_calls: Vec<Value> = reply
            .calls
            .iter()
            .enumerate()
            .filter(|(index, _)| !reviewable.contains(index))
            .map(|(_, call)| json!({"name":call.name,"arguments":call.arguments}))
            .collect();
        let mut precheck = Vec::new();
        if let Some(actor) = world.actor(&s.actor_id) {
            for state in actor.needs.states() {
                if matches!(
                    state.band,
                    protocol::NeedBand::Urgent | protocol::NeedBand::Collapse
                ) {
                    precheck.push(format!("{}：{}", state.need, state.value));
                }
            }
            for condition in actor.needs.active_conditions() {
                precheck.push(format!("{}：{}", condition.kind.label(), condition.source));
            }
        }
        let other_high = draft_calls.iter().any(|call| {
            call["name"] == "mode_action"
                || call["name"] == "offer_invitation"
                || call["name"] == "reply_invitation"
        });
        let conflict_active = s.world_behavior.conflict_actively_allowed();
        let property_active = s.world_behavior.property_actively_allowed();
        let insult_active = s.world_behavior.insult_actively_allowed();
        let deception_active = s.world_behavior.deception_actively_allowed();
        let high_risk = other_high
            || (draft_categories.conflict && !conflict_active)
            || (draft_categories.property && !property_active)
            || (draft_categories.insult && !insult_active)
            || (draft_categories.deception && !deception_active);
        let risk = if high_risk { "high" } else { "medium" };
        let available_actions = if world.features().actions_core {
            crate::action_pool::available_actions(&observation, &s.world_behavior)
        } else {
            Vec::new()
        };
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
        let mental = s.mental_models_for(&[], 8);
        let intents = if world.features().growth_intent_goal {
            super::input::intent_hints(world, s)
        } else {
            Vec::new()
        };
        let pending_lessons: Vec<_> = if world.features().growth_pending_lessons {
            s.pending_lessons
                .iter()
                .map(|lesson| {
                    json!({
                        "text": lesson.text,
                        "since": kernel::clock_string(lesson.created_at),
                        "repeated": lesson.repeated,
                        "hint": "这条教训还没在行为中体现；当前情境相关时，先在 decision.calls 里执行它"
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let staleness_limit = last_seen_limit(
            self.growth_rules.last_seen_staleness_minutes,
            s.personality,
            world.features().growth_calibration_feedback,
        );
        let last_seen: Vec<_> = if world.features().growth_last_seen {
            s.last_seen
                .iter()
                .map(|(id, seen)| {
                    let staleness = (world.minutes() - seen.at).max(0.0);
                    json!({
                        "id": id,
                        "name": seen.name,
                        "last_seen_at": kernel::clock_string(seen.at),
                        "last_seen_where": world.topo.locale_name(&seen.locale),
                        "staleness_minutes": staleness,
                        "stale": staleness > staleness_limit
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let recent_calibration = if world.features().growth_calibration_feedback {
            s.calibration_records.last().map(|record| {
                json!({
                    "summary": record.summary,
                    "adjustments": record.adjustments,
                    "applied_since": record.clock,
                    "rounds_since": s.calibration_rounds
                })
            })
        } else {
            None
        };
        let structured_lessons: Vec<protocol::LessonView> =
            if world.features().growth_pre_reflection_v3 && !survival_priority_mode {
                s.lessons_for_context(
                    &observation,
                    10,
                    crate::session::LessonContextKind::PreReflection,
                    world.game_mode(),
                )
                .into_iter()
                .cloned()
                .collect()
            } else {
                Vec::new()
            };
        let offered_lessons: std::collections::BTreeMap<String, protocol::LessonView> =
            structured_lessons
                .iter()
                .map(|lesson| (lesson.lesson_id.clone(), lesson.clone()))
                .collect();
        let applicable_lessons: Vec<String> =
            if world.features().growth_lesson_injection && !offered_lessons.is_empty() {
                s.applicable_lessons_for_context(
                    &observation,
                    crate::session::LessonContextKind::PreReflection,
                    world.game_mode(),
                )
                .into_iter()
                .filter(|lesson| offered_lessons.contains_key(&lesson.lesson_id))
                .map(|lesson| lesson.lesson_id.clone())
                .collect()
            } else {
                Vec::new()
            };
        let risk_factors: Vec<Value> = environment_risk_factors(world, &s.actor_id)
            .into_iter()
            .map(|factor| {
                json!({
                    "factor": factor.text,
                    "severity": factor.severity.label()
                })
            })
            .collect();
        let environment_reminder = environment_retried.then_some(
            "草案存在未充分评估的环境风险，或高风险草案缺少明确动机/目标合理性。请明确判断是否继续：环境风险在 risk_note 说明影响，必要时 correction_needed=true 改成室内、短时、延后或先处理需求；高风险草案需给出生存/资源/目标/关系动机或中高目标合理性，并让 risk 至少与风险程度相称。",
        );
        let body = if chat {
            let chat_view = world
                .active_chat(&s.actor_id)
                .map(|item| crate::interaction::observation(world, &s.actor_id, item));
            let recent: Vec<_> = s
                .chat
                .messages
                .iter()
                .rev()
                .take(8)
                .rev()
                .cloned()
                .collect();
            json!({
                "task": "交谈发言前自省：输出 JSON 自省结果，确认或修正这次发言；不执行动作。",
                "time": world.clock(),
                "character": s.instructions,
                "chat": chat_view,
                "recent_messages": recent,
                "pending_turn": s.chat.pending,
                "goals": goals,
                "recent_memories": memories,
                "mental_models": mental.clone(),
                "intent_without_goal": intents.clone(),
                "pending_lessons": pending_lessons.clone(),
                "people_last_seen": last_seen.clone(),
                "recent_calibration": recent_calibration.clone(),
                "personality": s.personality,
                "self_model": s.self_model,
                "relevant_lessons": consolidated_lessons(s),
                "structured_lessons": structured_lessons.clone(),
                "survival_emergency": survival_emergency.clone(),
                "precheck": precheck,
                "available_actions": available_actions.clone(),
                "draft": {
                    "thought": reply.thought,
                    "calls": draft_calls,
                    "kept_calls": kept_calls,
                    "risk": risk,
                    "importance": if risk == "high" { 0.8 } else { 0.6 }
                },
                "survival_reminder": survival_retried.then_some(
                    "你忽略了 severe 生存威胁，请重新评估；仍可推迟，但必须说明理由。"
                ),
                "risk_factors": risk_factors.clone(),
                "environment_reminder": environment_reminder,
                "legal_actions": legal
            })
        } else {
            json!({
                "task": "行动前自省：输出 JSON 自省结果，确认或修正草案；不执行动作。",
                "time": world.clock(),
                "character": s.instructions,
                "observation": observation,
                "goals": goals,
                "recent_memories": memories,
                "mental_models": mental.clone(),
                "intent_without_goal": intents.clone(),
                "pending_lessons": pending_lessons.clone(),
                "people_last_seen": last_seen.clone(),
                "recent_calibration": recent_calibration.clone(),
                "last_reflection": s.last_action_reflection,
                "personality": s.personality,
                "self_model": s.self_model,
                "relevant_lessons": consolidated_lessons(s),
                "structured_lessons": structured_lessons,
                "precheck": precheck,
                "available_actions": available_actions,
                "draft": {
                    "thought": reply.thought,
                    "calls": draft_calls,
                    "kept_calls": kept_calls,
                    "risk": risk,
                    "importance": if risk == "high" { 0.8 } else { 0.6 }
                },
                "survival_reminder": survival_retried.then_some(
                    "你忽略了 severe 生存威胁，请重新评估；仍可推迟，但必须说明理由。"
                ),
                "risk_factors": risk_factors,
                "environment_reminder": environment_reminder,
                "legal_actions": legal
            })
        };
        let survival_assessment = world.features().survival_threats_pre_assessment && !chat;
        let tools = vec![action_reflection::tool_definition(survival_assessment)];
        let tools_json = serde_json::to_string(&tools).expect("工具定义可序列化");
        let mut system = prompts::action_reflection_system();
        if world.features().growth_intent_goal {
            system.push_str("\n\n");
            system.push_str(prompts::ACTION_REFLECTION_GOAL_RULE);
        }
        if world.features().growth_pending_lessons {
            system.push_str("\n\n");
            system.push_str(prompts::PENDING_LESSON_RULE);
        }
        if world.features().growth_permission_guard {
            system.push_str("\n\n");
            system.push_str(prompts::PERMISSION_RULE);
        }
        if world.features().growth_last_seen {
            system.push_str("\n\n");
            system.push_str(prompts::LAST_SEEN_RULE);
        }
        if world.features().growth_calibration_feedback {
            system.push_str("\n\n");
            system.push_str(prompts::CALIBRATION_RULE);
        }
        if world.features().growth_pre_reflection_v3 && !survival_priority_mode {
            system.push_str("\n\n");
            system.push_str(prompts::STRUCTURED_LESSON_RULE);
            system.push_str("\n\n");
            system.push_str(prompts::META_LESSON_RULE);
        }
        if survival_emergency.is_some() {
            system.push_str("\n\n");
            system.push_str(prompts::SURVIVAL_SHORT_CIRCUIT_RULE);
        }
        if survival_assessment {
            system.push_str("\n\n");
            system.push_str(prompts::SURVIVAL_PRE_THREAT_RULE);
        }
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
                    "action_reflection_skipped",
                    json!({"reason":"额度不足","estimated":estimated}),
                )
                .request(request_id),
            );
            return false;
        }

        // 自省观察也已经送给模型；它被采纳时会推进 acknowledged。若这里不先推进
        // delivered，下一次恢复就会出现 acknowledged > delivered。
        s.cursors.delivered = s.cursors.delivered.max(cursor);
        self.state.next_request += 1;
        let stamp = RequestStamp {
            id: self.state.next_request,
            epoch: self.state.epoch,
            revision: world.actor(&s.actor_id).map_or(0, |a| a.actions.revision),
            seen_cursor: cursor,
            sim_minutes: world.minutes(),
            reserved_tokens: reserve,
            day: kernel::calendar::day_index(world.minutes()),
            sent_bytes,
            prefix_digest: 0,
            kind: RequestKind::ActionReflection,
        };
        s.daily.charge(reserve);
        self.state.lifetime.charge(reserve);
        self.ledger_open(s, &stamp, RequestKind::ActionReflection, estimated);
        if survival_priority_mode {
            self.record(
                world,
                s,
                Trace::new(
                    "survival_priority_mode",
                    json!({
                        "emergency": survival_emergency.is_some(),
                        "severe_threat": severe_threat,
                        "autopilot": s.autopilot.active
                    }),
                )
                .request(stamp.id),
            );
        }
        s.in_flight = Some(stamp.clone());
        s.last_request_id = stamp.id;
        let request = super::AgentRequest {
            actor_id: s.actor_id.clone(),
            session_id: s.id,
            stamp,
            messages,
            tools,
            max_output_tokens,
            survival_assessment: world.features().survival_threats_pre_assessment && !chat,
        };
        self.record(
            world,
            s,
            Trace::new(
                "action_reflection_request",
                json!({"request":request,"estimated_tokens":estimated}),
            )
            .request(request.stamp.id),
        );
        self.pending_action_reflections.insert(
            s.actor_id.clone(),
            PendingActionReflection {
                draft: reply.clone(),
                original_stamp: original_stamp.clone(),
                reviewable,
                kind: if chat {
                    RequestKind::Chat
                } else {
                    RequestKind::Life
                },
                survival_threats,
                survival_retried,
                environment_retried,
                needs_before,
                offered_lessons,
                applicable_lessons,
                world_behavior: s.world_behavior,
            },
        );
        self.queued_action_reflections.push(request);
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_action_reflection(
        &self,
        world: &World,
        actor: &str,
        pending: &PendingActionReflection,
        reply: Result<ModelReply, ModelError>,
        at: f64,
        reflection_id: u64,
        personality: protocol::PersonalityView,
        allow_gate_retry: bool,
    ) -> Resolution {
        let fallback =
            |view: Option<ActionReflectionView>| fallback_resolution(pending, view, reflection_id);
        let reply = match reply {
            Ok(reply) => reply,
            Err(_) => return fallback(None),
        };
        let Some(call) = reply
            .calls
            .iter()
            .find(|call| call.name == TOOL)
            .filter(|_| reply.calls.iter().filter(|call| call.name == TOOL).count() == 1)
        else {
            return fallback(None);
        };
        let parsed = serde_json::to_string(&call.arguments)
            .ok()
            .and_then(|text| ActionReflectionReply::parse(&text).ok());
        let Some(parsed) = parsed else {
            return fallback(None);
        };
        if world.features().survival_threats_pre_assessment
            && allow_gate_retry
            && !pending.survival_retried
            && severe_ignored(
                pending.survival_threats.as_ref(),
                parsed.survival_threat_assessment.as_ref(),
            )
        {
            return Resolution::RetrySurvival;
        }
        // 只认这次请求真正注入过的教训：模型编造或引用被过滤掉的 id 一律丢弃。
        let lessons = &pending.offered_lessons;
        let low_confidence = world.features().growth_stage1_enabled
            && world.features().growth_low_confidence_lessons;
        let mut view = parsed.view(
            at,
            lessons,
            world.features().growth_pre_reflection_v3,
            low_confidence,
        );
        if !world.features().survival_threats_pre_assessment {
            view.survival_threat_assessment = None;
        }
        let severe_priority = pending
            .survival_threats
            .as_ref()
            .is_some_and(|block| block.has_threat(protocol::SurvivalThreatSeverity::Severe));
        if world.features().survival_short_circuit
            && (severe_priority
                || world.actor(actor).is_some_and(|a| {
                    crate::observation::survival_emergency(world, actor, a, &self.behavior_rules)
                        .is_some()
                }))
        {
            view.referenced_lessons.clear();
            view.lesson_applicability.clear();
            view.lesson_usage_plan.clear();
        }
        if !parsed.reflection.correction_needed {
            let thought = if parsed.internal_thought.trim().is_empty() {
                pending.draft.thought.clone()
            } else {
                parsed.internal_thought.clone()
            };
            if draft_has_invalid_action(pending) {
                return fallback(Some(view));
            }
            if let Some(required) = environment_required_for_draft(
                world,
                actor,
                pending,
                &parsed.reflection,
                personality.caution,
            ) {
                if reflection_risk_rank(parsed.reflection.risk) < reflection_risk_rank(required) {
                    if allow_gate_retry && !pending.environment_retried {
                        return Resolution::RetryEnvironment;
                    }
                    let alternatives = world
                        .weather_context(actor)
                        .map(|context| context.indoor_alternatives)
                        .unwrap_or_default();
                    return Resolution::Blocked {
                        view,
                        calls: environment_block_calls(&alternatives, reflection_id),
                        thought,
                        reason: "environment_risk_blocked",
                    };
                }
            }
            if caution_blocks(personality.caution, &parsed.reflection)
                && !worldview_permits_conflict(&pending.world_behavior, &pending.draft.calls)
            {
                if allow_gate_retry && !pending.environment_retried {
                    return Resolution::RetryEnvironment;
                }
                return Resolution::Blocked {
                    view,
                    calls: caution_block_calls(reflection_id),
                    thought,
                    reason: "caution_blocked",
                };
            }
            return Resolution::Accepted {
                view,
                calls: pending.draft.calls.clone(),
                thought,
            };
        }
        if parsed.decision.confidence < confidence_min(personality.reflection_confidence)
            || parsed.decision.calls.is_empty()
        {
            return fallback(Some(view));
        }
        if parsed.decision.calls.iter().any(|call| {
            tools::validate_reflection_arguments(&call.action_id, &call.action_params).is_err()
                || (world.features().growth_permission_guard
                    && tools::reflection_permission_error(
                        world,
                        actor,
                        &call.action_id,
                        &call.action_params,
                    )
                    .is_some())
        }) {
            return fallback(Some(view));
        }
        let replacement: Vec<ToolCall> = parsed
            .decision
            .calls
            .iter()
            .enumerate()
            .map(|(index, call)| ToolCall {
                id: format!("ar{reflection_id}_{index}"),
                name: call.action_id.clone(),
                arguments: call.action_params.clone(),
            })
            .collect();
        let mut calls = Vec::new();
        let mut inserted = false;
        for (index, call) in pending.draft.calls.iter().enumerate() {
            if pending.reviewable.contains(&index) {
                if !inserted {
                    calls.extend(replacement.iter().cloned());
                    inserted = true;
                }
            } else {
                calls.push(call.clone());
            }
        }
        if !inserted {
            calls.extend(replacement);
        }
        Resolution::Accepted {
            view,
            calls,
            thought: if parsed.internal_thought.trim().is_empty() {
                pending.draft.thought.clone()
            } else {
                parsed.internal_thought
            },
        }
    }

    pub(super) fn take_action_reflection(
        &mut self,
        actor: &str,
    ) -> Option<PendingActionReflection> {
        self.pending_action_reflections.remove(actor)
    }
}

pub(super) fn severe_ignored(
    threats: Option<&protocol::SurvivalThreatsView>,
    assessment: Option<&protocol::SurvivalThreatAssessmentView>,
) -> bool {
    let Some(threats) = threats else {
        return false;
    };
    let severe: Vec<_> = threats
        .threats
        .iter()
        .filter(|threat| threat.severity == protocol::SurvivalThreatSeverity::Severe)
        .map(|threat| threat.kind)
        .collect();
    if severe.is_empty() {
        return false;
    }
    let Some(assessment) = assessment else {
        return true;
    };
    severe.iter().any(|kind| {
        !assessment
            .threats_seen
            .iter()
            .any(|seen| seen.kind == *kind)
    })
}

pub(super) fn calls_handle_threats(
    calls: &[ToolCall],
    threats: Option<&protocol::SurvivalThreatsView>,
) -> bool {
    let Some(threats) = threats else {
        return false;
    };
    let text = calls
        .iter()
        .map(|call| call.arguments.to_string())
        .collect::<String>();
    threats.threats.iter().any(|threat| {
        threat
            .treatment_locales
            .iter()
            .chain(&threat.treatment_props)
            .chain(&threat.treatment_verbs)
            .any(|token| text.contains(token))
    })
}

fn draft_has_invalid_action(pending: &PendingActionReflection) -> bool {
    pending.reviewable.iter().any(|index| {
        pending.draft.calls.get(*index).is_none_or(|call| {
            tools::validate_reflection_arguments(&call.name, &call.arguments).is_err()
        })
    })
}

fn fallback_resolution(
    pending: &PendingActionReflection,
    view: Option<ActionReflectionView>,
    reflection_id: u64,
) -> Resolution {
    let calls = if draft_has_invalid_action(pending) {
        vec![ToolCall {
            id: format!("ar{reflection_id}_wait"),
            name: "wait_for".into(),
            arguments: json!({"minutes": 10, "reason": "刚才的草案参数无效，先观察一会儿"}),
        }]
    } else {
        pending.draft.calls.clone()
    };
    Resolution::Fallback {
        view,
        calls,
        thought: pending.draft.thought.clone(),
    }
}

pub(super) fn consolidated_lessons(s: &Session) -> Vec<Value> {
    let mut lessons: Vec<_> = s
        .memory
        .records
        .iter()
        .filter(|m| {
            m.source == protocol::EvidenceSource::Consolidated
                && m.status != protocol::MemoryStatus::Superseded
        })
        .collect();
    lessons.sort_by(|a, b| {
        b.at.total_cmp(&a.at)
            .then_with(|| b.memory_id.cmp(&a.memory_id))
    });
    lessons
        .into_iter()
        .take(6)
        .map(|m| json!({"text": m.text, "tags": m.tags, "importance": m.importance}))
        .collect()
}

fn reflection_memories(s: &Session) -> Vec<Value> {
    let mut records: Vec<_> = s
        .memory
        .records
        .iter()
        .filter(|m| m.status != protocol::MemoryStatus::Superseded)
        .collect();
    records.sort_by(|a, b| {
        b.at.total_cmp(&a.at)
            .then_with(|| b.memory_id.cmp(&a.memory_id))
    });
    records
        .into_iter()
        .take(12)
        .map(|m| {
            json!({
                "at": m.at,
                "clock": kernel::clock_string(m.at),
                "kind": m.kind,
                "source": m.source,
                "status": m.status,
                "confidence": m.confidence,
                "text": m.text
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn threat_block() -> protocol::SurvivalThreatsView {
        protocol::SurvivalThreatsView {
            threats: vec![protocol::SurvivalThreatView {
                kind: protocol::SurvivalThreatKind::Injury,
                severity: protocol::SurvivalThreatSeverity::Severe,
                approximate: false,
                detail: "受伤".into(),
                health_loss_per_hour: Some(3.6),
                eta_minutes: None,
                distance: None,
                treatment: vec!["去甲地包扎".into()],
                treatment_locales: vec!["loc_a".into()],
                treatment_props: vec!["bandage".into()],
                treatment_verbs: vec!["包扎".into()],
            }],
            autopilot_active: false,
            message: String::new(),
        }
    }

    fn reflection_part(
        risk: protocol::ReflectionRisk,
        motive: &str,
        target: &str,
    ) -> crate::action_reflection::ReflectionPart {
        crate::action_reflection::ReflectionPart {
            self_question: String::new(),
            predicted_outcome: String::new(),
            motive: motive.into(),
            target_justification: target.into(),
            goal_alignment: protocol::ReflectionGoalAlignment::Medium,
            risk,
            risk_note: String::new(),
            alternative_considered: String::new(),
            expected_cost: String::new(),
            uncertainty: 0.0,
            counterfactual: String::new(),
            second_best: String::new(),
            target_presence_confidence: 1.0,
            correction_needed: false,
        }
    }

    #[test]
    fn high_risk_draft_needs_justification_when_caution_is_high() {
        let risky = reflection_part(protocol::ReflectionRisk::High, "none", "none");
        assert!(!caution_blocks(0.5, &risky), "默认谨慎度不拦");
        assert!(caution_blocks(0.8, &risky));
        assert!(!caution_blocks(
            0.8,
            &reflection_part(protocol::ReflectionRisk::High, "survival", "none")
        ));
        assert!(!caution_blocks(
            0.8,
            &reflection_part(protocol::ReflectionRisk::High, "none", "medium")
        ));
        assert!(!caution_blocks(
            0.8,
            &reflection_part(protocol::ReflectionRisk::Medium, "none", "none")
        ));
    }

    #[test]
    fn environment_risk_gate_scales_with_severity_and_caution() {
        let severe = vec![RiskFactor {
            text: "雷暴（露天）".into(),
            severity: EnvironmentRisk::Severe,
        }];
        assert_eq!(
            required_environment_risk(&severe, 0.5),
            Some(protocol::ReflectionRisk::High)
        );
        let mild = vec![RiskFactor {
            text: "小雨（露天）".into(),
            severity: EnvironmentRisk::Mild,
        }];
        assert_eq!(required_environment_risk(&mild, 0.5), None);
        assert_eq!(
            required_environment_risk(&mild, 0.8),
            Some(protocol::ReflectionRisk::Medium)
        );
    }

    #[test]
    fn environment_block_prefers_indoor_then_wait() {
        let calls = environment_block_calls(&[], 7);
        assert_eq!(calls[0].name, "wait_for");
        let alt = protocol::IndoorAlternative {
            locale: "loc_in".into(),
            name: "屋里".into(),
            minutes: 2.0,
        };
        let calls = environment_block_calls(&[alt], 7);
        assert_eq!(calls[0].name, "run_actions");
        assert_eq!(
            calls[0].arguments["actions"][0]["intent"]["locale"],
            "loc_in"
        );
        assert_eq!(caution_block_calls(7)[0].name, "wait_for");
    }

    #[test]
    fn social_initiative_scales_the_last_seen_limit() {
        let mut p = protocol::PersonalityView::default();
        assert_eq!(last_seen_limit(60.0, p, true), 60.0);
        assert_eq!(last_seen_limit(60.0, p, false), 60.0);
        p.social_initiative = 1.0;
        assert_eq!(last_seen_limit(60.0, p, true), 30.0);
        p.social_initiative = 0.0;
        assert_eq!(last_seen_limit(60.0, p, true), 90.0);
    }

    #[test]
    fn reflection_confidence_scales_the_correction_threshold() {
        assert_eq!(confidence_min(0.5), 0.55);
        assert!(confidence_min(1.0) > confidence_min(0.0));
    }

    #[test]
    fn calls_that_reach_a_treatment_target_count_as_handled() {
        let calls = vec![ToolCall {
            id: "c1".into(),
            name: "run_actions".into(),
            arguments: json!({"actions":[{"intent":{"verb":"前往","locale":"loc_a"}}]}),
        }];
        assert!(calls_handle_threats(&calls, Some(&threat_block())));
        let unrelated = vec![ToolCall {
            id: "c2".into(),
            name: "run_actions".into(),
            arguments: json!({"actions":[{"intent":{"verb":"前往","locale":"loc_b"}}]}),
        }];
        assert!(!calls_handle_threats(&unrelated, Some(&threat_block())));
    }
}
