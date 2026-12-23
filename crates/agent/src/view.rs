//! 会话与世界结果的观察仪投影，保持有界并保留可追溯的原始事件。
//! 分两份：名册里每拍带的状态（`view`，每位村民每拍算一次，只放便宜的），和角色卡细节
//! （`detail`，有连接看着这位村民时才算）。
mod memory_page;
use crate::{
    event, interaction,
    memory::{self, MemoryStatus, TEXT_PREVIEW_CHARS},
    observation,
    runtime::ResidentRuntime,
    session::{Goal, GoalStatus, PendingTool, PlanStepStatus, Session},
};
use kernel::{world::Actor, World};
use protocol::{
    AgentState, AgentWaitView, AllianceView, CharacterStateView, EnvironmentBarricadeView,
    EnvironmentBrokenPropView, EnvironmentDetailView, EnvironmentFireView, EnvironmentMarkView,
    EnvironmentTrapView, FactKind, GoalMark, MentalModelView, PerceptionView, PlanStepStatusView,
    PlanStepView, PromiseView, ResidentAgentView, ResidentDetailView, ResidentGoalView,
    ResidentMemoryView, ResidentUsage, SocialMemberView, SocialOfferView,
};

/// 观察仪各列表的上限。
const GOALS_SHOWN: usize = 12;
const RESULTS_SHOWN: usize = 6;
const INTERACTIONS_SHOWN: usize = 6;
const MEMORIES_SHOWN: usize = 8;
const EVENTS_PER_MEMORY: usize = 4;
const EVENT_TEXT_SHOWN: usize = 600;

/// 村民姓名；世界里没有这个人时退回编号。
pub(crate) fn actor_name(world: &World, id: &str) -> String {
    world
        .actor(id)
        .map_or_else(|| id.to_string(), |a| a.name.clone())
}

/// 村民此刻的状态与说明；按严重程度从前往后判断。状态是枚举，前端按值查文案。
/// 在等时另给结构化的等待：角色卡「正在」一栏按它写等什么、几点醒。
fn state_label(
    world: &World,
    s: &Session,
    a: &Actor,
) -> (AgentState, String, Option<AgentWaitView>) {
    let actor = s.actor_id.as_str();
    let plain = |state, text: &str| (state, text.to_string(), None);
    if a.needs.body.dead {
        return plain(AgentState::Dead, "停止决策；需要明确的复活手段");
    }
    if a.possession.is_some() {
        return plain(AgentState::Manual, "玩家正在附身，AI 暂停决策");
    }
    if let Some(reason) = s.pause_reason() {
        return plain(AgentState::paused(s.pause_kind()), reason);
    }
    if a.needs.incapacitated() {
        return plain(AgentState::Rescue, a.needs.limitation());
    }
    if world.active_chat(actor).is_some() {
        let doing = if world.chat_turn(actor) {
            "正在考虑如何回应"
        } else {
            "正在听其他人说话"
        };
        return plain(AgentState::Chatting, doing);
    }
    if a.current.interaction.is_some() {
        let text = format!("{}；等待双方活动结束", a.current.verb);
        return plain(AgentState::Interacting, &text);
    }
    if s.in_flight.is_some() {
        return if s.notebook.request.is_some() {
            plain(AgentState::Reflecting, "正在根据新增经历总结并提炼主题")
        } else {
            plain(AgentState::Thinking, "正在等待模型响应")
        };
    }
    match s.pending.first() {
        Some(PendingTool::Actions { .. }) => {
            return plain(AgentState::Acting, "等待世界返回动作结果")
        }
        Some(PendingTool::Interaction { .. }) => {
            return plain(AgentState::Interacting, "等待世界返回双方活动结果")
        }
        Some(PendingTool::Wait {
            until,
            call,
            event,
            invitation,
            ..
        }) => {
            let reason = if invitation.is_some() {
                "等待对方回应邀请"
            } else {
                call.arguments["reason"].as_str().unwrap_or("等待事件")
            };
            let text = format!("{reason} · 最迟 {} 再看", kernel::clock_string(*until));
            let wait = AgentWaitView {
                reason: reason.into(),
                until: *until,
                event: *event,
            };
            return (AgentState::Waiting, text, Some(wait));
        }
        None => {}
    }
    if s.streaks.model_failures > 0 && s.streaks.retry_at > 0 {
        let text = format!("模型请求失败 {} 次，稍后自动重试", s.streaks.model_failures);
        return plain(AgentState::Waiting, &text);
    }
    if let Some(sleep) = s.sleep() {
        let text = format!(
            "{} · {} 再看",
            sleep.reason,
            kernel::clock_string(sleep.until)
        );
        // 搁置的唤醒：到点再看；收得到要紧通知的，通知来了也会提前醒
        let wait = AgentWaitView {
            reason: sleep.reason.clone(),
            until: sleep.until,
            event: sleep.wake_on_notice.then_some(FactKind::Notice),
        };
        return (AgentState::Waiting, text, Some(wait));
    }
    plain(AgentState::Undecided, "等世界继续后决定下一步")
}

impl Session {
    /// 消耗页与额度页的按人一行。姓名要查世界，所以不是 `From`。
    pub fn usage(&self, world: &World) -> ResidentUsage {
        ResidentUsage {
            id: self.actor_id.clone(),
            name: actor_name(world, &self.actor_id),
            daily_calls: self.daily.calls,
            daily_tokens: self.daily.tokens,
            daily_input_tokens: self.daily.input_tokens,
            daily_cache_hit_tokens: self.daily.cache_hit_tokens,
            replies: self.tally.replies,
            stale_replies: self.tally.stale_replies,
            in_flight: self.in_flight.is_some(),
            paused: self
                .pause_reason()
                .map(|reason| format!("{}：{reason}", self.pause_kind().label())),
        }
    }
}

/// 最近定下或改过的进行中目标：画面上换了就冒灯泡。改动时刻相同时取编号靠前的。
fn latest_goal(s: &Session) -> Option<GoalMark> {
    let mut latest: Option<&Goal> = None;
    for goal in s.goals.values().filter(|g| g.status == GoalStatus::Active) {
        if latest.is_none_or(|l| goal.updated_at > l.updated_at) {
            latest = Some(goal);
        }
    }
    latest.map(|g| GoalMark {
        id: g.id.clone(),
        updated_at: g.updated_at,
    })
}

/// 进行中和暂停的目标在前，其余按更新时间倒序。
fn goal_views(s: &Session) -> Vec<ResidentGoalView> {
    let mut goals: Vec<_> = s.goals.values().collect();
    goals.sort_by(|l, r| {
        r.status
            .is_open()
            .cmp(&l.status.is_open())
            .then_with(|| r.updated_at.total_cmp(&l.updated_at))
    });
    goals
        .into_iter()
        .take(GOALS_SHOWN)
        .map(|g| ResidentGoalView {
            id: g.id.clone(),
            title: g.title.clone(),
            status: g.status,
            reason: g.reason.clone(),
            commitment: g.commitment.clone(),
            next_steps: g.next_steps.clone(),
            plan_steps: g
                .plan_steps
                .iter()
                .map(|step| PlanStepView {
                    id: step.id.clone(),
                    title: step.title.clone(),
                    status: match step.status {
                        PlanStepStatus::Pending => PlanStepStatusView::Pending,
                        PlanStepStatus::Active => PlanStepStatusView::Active,
                        PlanStepStatus::Done => PlanStepStatusView::Done,
                        PlanStepStatus::Failed => PlanStepStatusView::Failed,
                        PlanStepStatus::Skipped => PlanStepStatusView::Skipped,
                    },
                    depends_on: step.depends_on,
                    locale: step.locale.clone(),
                    verb: step.verb.clone(),
                    action_id: step.action_id.clone(),
                    minutes: step.minutes,
                    fallback: step.fallback.clone(),
                })
                .collect(),
            updated_at: g.updated_at,
        })
        .collect()
}

fn environment_detail(world: &World, actor: &str, locale: &str) -> Option<EnvironmentDetailView> {
    let view = world.environment_view(actor, locale);
    if view == Default::default() {
        return None;
    }
    Some(EnvironmentDetailView {
        traps: view
            .traps
            .into_iter()
            .map(|trap| EnvironmentTrapView {
                id: trap.id,
                locale: trap.locale,
                kind: trap.kind,
                owner_name: actor_name(world, &trap.owner),
                owner: trap.owner,
                expires_minutes: trap.expires_minutes,
            })
            .collect(),
        fires: view
            .fires
            .into_iter()
            .map(|fire| EnvironmentFireView {
                locale: fire.locale,
                owner_name: actor_name(world, &fire.owner),
                owner: fire.owner,
                intensity: fire.intensity,
                expires_minutes: fire.expires_minutes,
            })
            .collect(),
        barricades: view
            .barricades
            .into_iter()
            .map(|barricade| EnvironmentBarricadeView {
                locale: barricade.locale,
                owner_name: actor_name(world, &barricade.owner),
                owner: barricade.owner,
                expires_minutes: barricade.expires_minutes,
            })
            .collect(),
        broken_props: view
            .broken_props
            .into_iter()
            .map(|id| EnvironmentBrokenPropView {
                name: world
                    .topo
                    .prop(&id)
                    .map_or_else(|| id.clone(), |prop| prop.name.clone()),
                id,
            })
            .collect(),
        marks: view
            .marks
            .into_iter()
            .map(|mark| EnvironmentMarkView {
                locale: mark.locale,
                owner_name: actor_name(world, &mark.owner),
                owner: mark.owner,
                symbol: mark.symbol,
            })
            .collect(),
    })
}

fn recent_results(a: &Actor) -> Vec<protocol::ActionResultView> {
    let mut results: Vec<_> = a
        .actions
        .groups
        .values()
        .flat_map(|g| g.results.iter().map(move |r| (g, r)))
        .collect();
    results.sort_by(|(_, a), (_, b)| {
        b.ended_at
            .total_cmp(&a.ended_at)
            .then_with(|| b.event_ids.cmp(&a.event_ids))
    });
    results
        .into_iter()
        .take(RESULTS_SHOWN)
        .map(|(g, r)| protocol::ActionResultView {
            result: r.clone(),
            verb_kind: kernel::action_state::result_verb_kind(g, r),
        })
        .collect()
}

/// 最新的有效记忆，同一件事只出现一次；每条附上来源事件的节选。
fn memory_views(s: &Session, a: &Actor) -> Vec<ResidentMemoryView> {
    let mut memories: Vec<_> = s
        .memory
        .records
        .iter()
        .filter(|m| m.status != MemoryStatus::Superseded)
        .collect();
    memories.sort_by(|a, b| {
        b.at.total_cmp(&a.at)
            .then_with(|| b.memory_id.cmp(&a.memory_id))
    });
    memory::distinct_records(memories, MEMORIES_SHOWN)
        .into_iter()
        .map(|m| ResidentMemoryView {
            memory_id: m.memory_id,
            kind: m.kind,
            source: m.source,
            status: m.status,
            confidence: m.confidence,
            text: m.text.chars().take(TEXT_PREVIEW_CHARS).collect(),
            at: m.at,
            tags: m.tags.clone(),
            importance: m.importance,
            replaces: m.replaces.clone(),
            events: m
                .event_ids
                .iter()
                .rev()
                .take(EVENTS_PER_MEMORY)
                .filter_map(|id| event(a, *id))
                .cloned()
                .map(|mut e| {
                    e.text = e.text.chars().take(EVENT_TEXT_SHOWN).collect();
                    e
                })
                .collect(),
        })
        .collect()
}

/// 一位村民「记着的事」的缓存，由运行器持有，不存档。记忆每变一次修订号就加一，会话和修订号都没变
/// 就用上次算好的，不必每次把全部记忆排一遍序；来源事件写下后不再改，所以不用另外看。
#[derive(Debug, Default)]
pub(crate) struct MemoryViews {
    /// 会话编号、记忆修订号，和按它们算出的那一份
    cached: Option<(u64, u64, Vec<ResidentMemoryView>)>,
}

impl MemoryViews {
    fn get(&mut self, s: &Session, a: &Actor) -> Vec<ResidentMemoryView> {
        match &self.cached {
            Some((session, revision, views))
                if (*session, *revision) == (s.id, s.memory.revision) =>
            {
                views.clone()
            }
            _ => {
                let views = memory_views(s, a);
                self.cached = Some((s.id, s.memory.revision, views.clone()));
                views
            }
        }
    }
}

impl ResidentRuntime {
    /// 名册里每拍带的状态：每位村民每拍算一次，不排序、不整份抄记忆。
    pub fn view(&self, world: &World, actor: &str) -> Option<ResidentAgentView> {
        let s = self.session(actor)?;
        let a = world.actor(actor)?;
        let (state, reason, wait) = state_label(world, s, a);
        Some(ResidentAgentView {
            state,
            reason,
            wait,
            latest_goal: latest_goal(s),
            declined_invitation: world
                .interactions()
                .latest_declined_offer(actor)
                .map(|i| i.id.clone()),
        })
    }

    /// 角色卡细节：目标、最近的动作结果、互动和记着的事。有连接看着这位村民时 host 才来取。
    pub fn detail(&mut self, world: &World, actor: &str) -> Option<ResidentDetailView> {
        let a = world.actor(actor)?;
        let (s, memories) = self.session_with_memory_views(actor)?;
        let show_resources = world.features().resources;
        let show_skills = show_resources && world.features().skills;
        Some(ResidentDetailView {
            goals: goal_views(s),
            results: recent_results(a),
            interactions: world
                .interactions()
                .for_actor(actor)
                .into_iter()
                .take(INTERACTIONS_SHOWN)
                .map(|i| interaction::summary(world, i))
                .collect(),
            memories: memories.get(s, a),
            states: a
                .states
                .iter()
                .map(|state| CharacterStateView {
                    kind: state.kind.as_str().into(),
                    label: state.kind.label().into(),
                    source: state.source.clone(),
                    target: state.target.clone(),
                    target_name: state.target.as_deref().map(|id| actor_name(world, id)),
                    remaining_minutes: state.remaining_minutes(world.minutes()),
                    magnitude: state.magnitude,
                    visibility: state.kind.visibility().as_str().into(),
                    blocks_action: state.kind.blocks_action(),
                })
                .collect(),
            reflection: s.last_action_reflection.clone(),
            outcome_records: s.outcome_records.clone(),
            consolidation_records: s.consolidation_records.clone(),
            calibration_records: s.calibration_records.clone(),
            wisdom: wisdom_summary(s),
            personality: Some(s.personality),
            self_model: Some(s.self_model.clone()),
            pending_goal_adjustment: s.pending_goal_adjustment.clone(),
            mental_models: s
                .mental_models
                .values()
                .map(|model| MentalModelView {
                    target: model.target.clone(),
                    name: actor_name(world, &model.target),
                    goal_guess: model.goal_guess.clone(),
                    goal_confidence: model.goal_confidence,
                    knowledge_guess: model.knowledge_guess.clone(),
                    trust: model.trust,
                    hostility: model.hostility,
                    deception_risk: model.deception_risk,
                    evidence: model.evidence.clone(),
                    updated_at: model.updated_at,
                })
                .collect(),
            social_offers: world
                .social_offers_for(actor)
                .into_iter()
                .map(|offer| SocialOfferView {
                    id: offer.id,
                    from: offer.from.clone(),
                    from_name: actor_name(world, &offer.from),
                    kind: offer.kind.as_str().into(),
                    terms: offer.terms,
                    expires_minutes: (offer.expires_at - world.minutes()).max(0.0),
                })
                .collect(),
            alliances: world
                .alliances_for(actor)
                .into_iter()
                .map(|alliance| AllianceView {
                    id: alliance.id,
                    members: alliance
                        .members
                        .iter()
                        .map(|id| SocialMemberView {
                            id: id.clone(),
                            name: actor_name(world, id),
                        })
                        .collect(),
                    terms: alliance.terms,
                })
                .collect(),
            promises: world
                .promises_for(actor)
                .into_iter()
                .map(|promise| PromiseView {
                    id: promise.id,
                    from: promise.from.clone(),
                    from_name: actor_name(world, &promise.from),
                    to: promise.to.clone(),
                    to_name: actor_name(world, &promise.to),
                    content: promise.content,
                    due_clock: promise.due_clock,
                    status: promise.status.as_str().into(),
                })
                .collect(),
            environment: environment_detail(world, actor, &a.locus.locale),
            perception: Some(PerceptionView {
                light: world.light_level(actor).as_str().into(),
                exposure: world.exposure_at(actor),
            }),
            skills: if show_skills {
                a.skills
                    .iter()
                    .map(|(skill, level)| protocol::SkillView {
                        skill: *skill,
                        level: level.level,
                        xp: level.xp,
                    })
                    .collect()
            } else {
                vec![]
            },
            tools: if show_resources {
                world
                    .topo
                    .props()
                    .iter()
                    .filter(|p| world.inventory().carried_by(&p.id, actor))
                    .filter_map(|p| {
                        let tool = p.tool?;
                        Some(protocol::OwnedToolView {
                            id: p.id.clone(),
                            name: p.name.clone(),
                            kind: tool.kind,
                            durability: world.props().tool_durability(&p.id, tool.durability),
                            max_durability: tool.durability,
                        })
                    })
                    .collect()
            } else {
                vec![]
            },
            resource_nodes: if show_resources {
                world
                    .topo
                    .props()
                    .iter()
                    .filter(|p| {
                        p.locale == a.locus.locale && !p.withdrawn && world.sees_prop(actor, &p.id)
                    })
                    .filter_map(|p| {
                        let (action, recipe) = p
                            .verbs
                            .iter()
                            .filter_map(|v| v.action.as_ref())
                            .find_map(|action| action.resource.as_ref().map(|r| (action, r)))?;
                        let remaining = world.props().supply_remaining(&p.id, action)?;
                        Some(protocol::ResourceNodeView {
                            id: p.id.clone(),
                            name: p.name.clone(),
                            kind: recipe.resource,
                            locale: p.locale.clone(),
                            remaining,
                            capacity: action
                                .supply
                                .as_ref()
                                .map_or(remaining, |supply| supply.initial),
                            actions: p
                                .verbs
                                .iter()
                                .filter(|v| v.action.as_ref().is_some_and(|a| a.resource.is_some()))
                                .map(|v| v.verb.clone())
                                .collect(),
                            skill: Some(recipe.skill),
                            tool: recipe.tool,
                            owner: world
                                .props()
                                .owner(&p.id)
                                .and_then(|id| world.actor(id))
                                .map(|a| a.name.clone()),
                        })
                    })
                    .collect()
            } else {
                vec![]
            },
            relationships: world.relationship_views(actor),
            emotions: world.emotion_view(actor),
            conflicts: world.conflict_views(actor),
            culture: world.culture_view(),
            wallet: world.wallet_view(actor),
            bank: world.bank_view(actor),
            loans: world.loan_contracts(actor),
            owned_props: world.owned_props(actor),
            life: world.life_view(actor),
            employments: world.employment_contracts(actor),
            leases: world.lease_contracts(actor),
            lessons: s.lessons.values().cloned().collect(),
            lesson_merges: s.lesson_merges.clone(),
            pending_revisions: s.pending_revisions.clone(),
            pending_meta_lessons: s.pending_meta_lessons.clone(),
            revision_history: s.revision_history.clone(),
            lesson_usage_records: s.lesson_usage_feedback.clone(),
            meta_learning_records: s.meta_learning_records.clone(),
            lifecycle_records: s.lifecycle_records.clone(),
            stagnation_reviews: s.stagnation_reviews.clone(),
            autopilot_thoughts: s.autopilot_thoughts.clone(),
            survival_threats: world
                .features()
                .survival_threats_observation
                .then(|| observation::survival_threats_block(world, actor, a, s.autopilot.active))
                .flatten(),
        })
    }
}

/// 智慧摘要：从有界的成长记录现算，回答「这位村民有没有变更聪明」；纯观察，不参与世界行为。
/// 行动回顾、教训库和校准记录全空时没什么可说，返回 None，前端不显示这一栏。
fn wisdom_summary(s: &Session) -> Option<protocol::WisdomSummaryView> {
    let outcome_count = s.outcome_records.len();
    let calibration_count = s.calibration_records.len();
    let lesson_total = s.lessons.len();
    if outcome_count + calibration_count + lesson_total == 0 {
        return None;
    }
    // 预测准确度与趋势：回顾按时间先后存，只统计预判已知的回顾（unknown 不进分母，
    // 与目标推进率同口径）；趋势是后一半减前一半的已知准确占比。
    let known_accuracy_rate = |records: &[protocol::OutcomeRecordView]| {
        let known = records
            .iter()
            .filter(|record| record.prediction_accuracy != protocol::PredictionAccuracy::Unknown)
            .count();
        if known == 0 {
            return 0.0;
        }
        let hits = records
            .iter()
            .filter(|record| record.prediction_accuracy == protocol::PredictionAccuracy::Accurate)
            .count();
        hits as f64 / known as f64
    };
    let prediction_known_count = s
        .outcome_records
        .iter()
        .filter(|record| record.prediction_accuracy != protocol::PredictionAccuracy::Unknown)
        .count();
    let prediction_trend = if outcome_count >= 2 {
        let half = outcome_count / 2;
        known_accuracy_rate(&s.outcome_records[half..])
            - known_accuracy_rate(&s.outcome_records[..half])
    } else {
        0.0
    };
    // 目标推进率只统计进展已知的回顾；unknown 不参与分母。
    let known: Vec<&protocol::OutcomeRecordView> = s
        .outcome_records
        .iter()
        .filter(|record| record.goal_progress != protocol::GoalProgress::Unknown)
        .collect();
    let goal_advance_rate = if known.is_empty() {
        0.0
    } else {
        known
            .iter()
            .filter(|record| record.goal_progress == protocol::GoalProgress::Advanced)
            .count() as f64
            / known.len() as f64
    };
    // 教训库：活跃指未被拒绝或退役；有用率按模型口径 helpful / (helpful + harmful)。
    let active: Vec<&protocol::LessonView> = s
        .lessons
        .values()
        .filter(|lesson| {
            !matches!(
                lesson.status,
                protocol::LessonStatus::Rejected | protocol::LessonStatus::Retired
            )
        })
        .collect();
    let helpful: u32 = active.iter().map(|lesson| lesson.usage_stats.helpful).sum();
    let harmful: u32 = active.iter().map(|lesson| lesson.usage_stats.harmful).sum();
    let lesson_evaluated = helpful + harmful;
    Some(protocol::WisdomSummaryView {
        outcome_count: outcome_count as u32,
        prediction_accuracy: round3(known_accuracy_rate(&s.outcome_records)),
        prediction_known_count: prediction_known_count as u32,
        prediction_trend: round3(prediction_trend),
        goal_known_count: known.len() as u32,
        goal_advance_rate: round3(goal_advance_rate),
        lesson_total: lesson_total as u32,
        lesson_active: active.len() as u32,
        lesson_evaluated,
        lesson_useful_rate: round3(if lesson_evaluated == 0 {
            0.0
        } else {
            helpful as f64 / lesson_evaluated as f64
        }),
        lesson_referenced: active
            .iter()
            .map(|lesson| lesson.usage_stats.referenced)
            .sum(),
        calibration_count: calibration_count as u32,
        // 校准只看最近一条的各维 |delta| 之和，衡量最近一次人格漂移的强度。
        calibration_recent_drift: round3(s.calibration_records.last().map_or(0.0, |record| {
            record
                .adjustments
                .iter()
                .map(|adjustment| adjustment.delta.abs())
                .sum::<f64>()
        })),
    })
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(
        accuracy: protocol::PredictionAccuracy,
        progress: protocol::GoalProgress,
    ) -> protocol::OutcomeRecordView {
        protocol::OutcomeRecordView {
            sim_minutes: 1.0,
            clock: String::new(),
            summary: String::new(),
            prediction_accuracy: accuracy,
            goal_progress: progress,
            goal_note: String::new(),
            unexpected_effects: Vec::new(),
            lesson: String::new(),
            confidence_delta: 0.0,
            failure_attribution: None,
            lesson_effectiveness: Vec::new(),
            misapplication_signal: None,
        }
    }

    fn lesson(id: &str, status: protocol::LessonStatus) -> protocol::LessonView {
        protocol::LessonView {
            lesson_id: id.into(),
            text: "先看再动".into(),
            applicable_when: Vec::new(),
            not_applicable_when: Vec::new(),
            confidence: 0.5,
            evidence_for: Vec::new(),
            evidence_against: Vec::new(),
            usage_stats: Default::default(),
            status,
            created_at: 1.0,
            updated_at: 1.0,
            parent_lesson_id: None,
            generation: 0,
            origin: protocol::LessonOrigin::Direct,
            speculative: false,
        }
    }

    /// 智慧摘要从有界记录现算：预测准确度与趋势、目标推进率、教训有用率、最近校准漂移；
    /// 预判与目标进展都只把 unknown 之外的记录算进分母；什么记录都没有时返回空，前端不显示这一栏。
    #[test]
    fn wisdom_summary_computes_rates_and_stays_empty_without_records() {
        let mut s = Session::new(1, "r1", "先观察");
        assert!(wisdom_summary(&s).is_none());
        // 五条回顾：预判已知的四条里三条准（前两条准一半、后两条全准，趋势 +0.5），
        // 第五条预判 unknown；目标进展也有一条 unknown。两条 unknown 都不进分母。
        s.push_outcome(outcome(
            protocol::PredictionAccuracy::Accurate,
            protocol::GoalProgress::Advanced,
        ));
        s.push_outcome(outcome(
            protocol::PredictionAccuracy::Pessimistic,
            protocol::GoalProgress::Unknown,
        ));
        s.push_outcome(outcome(
            protocol::PredictionAccuracy::Accurate,
            protocol::GoalProgress::Advanced,
        ));
        s.push_outcome(outcome(
            protocol::PredictionAccuracy::Accurate,
            protocol::GoalProgress::Stalled,
        ));
        s.push_outcome(outcome(
            protocol::PredictionAccuracy::Unknown,
            protocol::GoalProgress::Advanced,
        ));
        // 活跃教训被评价 3 次（2 有用 1 不利）、引用 3 次；退役教训的统计不进有用率。
        let mut active = lesson("l1", protocol::LessonStatus::Supported);
        active.usage_stats.helpful = 2;
        active.usage_stats.harmful = 1;
        active.usage_stats.referenced = 3;
        s.lessons.insert("l1".into(), active);
        let mut retired = lesson("l2", protocol::LessonStatus::Retired);
        retired.usage_stats.helpful = 9;
        s.lessons.insert("l2".into(), retired);
        // 最近一次校准两维漂移，|0.1| + |-0.05| = 0.15。
        s.push_calibration(protocol::CalibrationRecordView {
            sim_minutes: 2.0,
            clock: String::new(),
            summary: "微调".into(),
            adjustments: vec![
                protocol::CalibrationAdjustmentView {
                    dimension: "caution".into(),
                    delta: 0.1,
                    reason: String::new(),
                    evidence: String::new(),
                },
                protocol::CalibrationAdjustmentView {
                    dimension: "exploration".into(),
                    delta: -0.05,
                    reason: String::new(),
                    evidence: String::new(),
                },
            ],
            personality_note: String::new(),
        });
        let wisdom = wisdom_summary(&s).expect("有记录时不该返回空");
        assert_eq!(wisdom.outcome_count, 5);
        assert_eq!(wisdom.prediction_accuracy, 0.75);
        assert_eq!(wisdom.prediction_known_count, 4);
        assert_eq!(wisdom.prediction_trend, 0.5);
        assert_eq!(wisdom.goal_known_count, 4);
        assert_eq!(wisdom.goal_advance_rate, 0.75);
        assert_eq!(wisdom.lesson_total, 2);
        assert_eq!(wisdom.lesson_active, 1);
        assert_eq!(wisdom.lesson_evaluated, 3);
        assert_eq!(wisdom.lesson_useful_rate, 0.667);
        assert_eq!(wisdom.lesson_referenced, 3);
        assert_eq!(wisdom.calibration_count, 1);
        assert_eq!(wisdom.calibration_recent_drift, 0.15);
    }
}
