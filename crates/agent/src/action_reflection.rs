//! 行动前自省的协议与校验。模型只提交一个 JSON 对象；确认或修正由运行器决定，
//! 这里不执行世界动作。
use protocol::{ActionReflectionView, ReflectionGoalAlignment, ReflectionRisk};
use serde::Deserialize;
use serde_json::{json, Value};

pub(crate) const TOOL: &str = "submit_action_reflection";
const CALLS_MAX: usize = 8;
const THOUGHT_CHARS: usize = 160;
const QUESTION_CHARS: usize = 80;
const OUTCOME_CHARS: usize = 120;
const RISK_NOTE_CHARS: usize = 80;
const ALTERNATIVE_CHARS: usize = 120;
const REASON_CHARS: usize = 120;
const COST_CHARS: usize = 80;
const MEMORY_NOTE_CHARS: usize = 160;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ActionReflectionReply {
    pub internal_thought: String,
    pub reflection: ReflectionPart,
    pub decision: DecisionPart,
    #[serde(default)]
    pub memory_note: String,
    #[serde(default)]
    pub evidence_used: Vec<String>,
    #[serde(default)]
    pub personality_influence: String,
    #[serde(default)]
    pub should_register_goal: bool,
    #[serde(default)]
    pub suggested_goal: String,
    #[serde(default)]
    pub referenced_lesson_ids: Vec<String>,
    #[serde(default)]
    pub lesson_applicability: Vec<ApplicabilityInput>,
    #[serde(default)]
    pub lesson_usage_plan: Vec<UsagePlanInput>,
    #[serde(default)]
    pub survival_threat_assessment: Option<protocol::SurvivalThreatAssessmentView>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ApplicabilityInput {
    pub lesson_id: String,
    pub verdict: protocol::LessonApplicabilityVerdict,
    #[serde(default)]
    pub matched_conditions: Vec<MatchedConditionInput>,
    #[serde(default)]
    pub reason: String,
    pub confidence: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MatchedConditionInput {
    pub condition_field: String,
    pub observed_value: String,
    pub from: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UsagePlanInput {
    pub lesson_id: String,
    pub usage: protocol::LessonUsageKind,
    #[serde(default)]
    pub how: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReflectionPart {
    pub self_question: String,
    pub predicted_outcome: String,
    #[serde(default)]
    pub motive: String,
    #[serde(default)]
    pub target_justification: String,
    pub goal_alignment: ReflectionGoalAlignment,
    pub risk: ReflectionRisk,
    pub risk_note: String,
    pub alternative_considered: String,
    #[serde(default)]
    pub expected_cost: String,
    #[serde(default)]
    pub uncertainty: f64,
    #[serde(default)]
    pub counterfactual: String,
    #[serde(default)]
    pub second_best: String,
    #[serde(default)]
    pub target_presence_confidence: f64,
    pub correction_needed: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DecisionPart {
    pub calls: Vec<DecisionCall>,
    pub confidence: f64,
    pub reason: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DecisionCall {
    pub action_id: String,
    pub action_params: Value,
}

impl ActionReflectionReply {
    pub(crate) fn parse(content: &str) -> Result<Self, String> {
        let text = content.trim();
        let text = text
            .strip_prefix("```json")
            .or_else(|| text.strip_prefix("```"))
            .and_then(|s| s.strip_suffix("```"))
            .unwrap_or(text)
            .trim();
        let text = match (text.find('{'), text.rfind('}')) {
            (Some(start), Some(end)) if start <= end => &text[start..=end],
            _ => text,
        };
        let reply: Self =
            serde_json::from_str(text).map_err(|e| format!("自省回复不是有效 JSON：{e}"))?;
        reply.validate()?;
        Ok(reply)
    }

    fn validate(&self) -> Result<(), String> {
        if self.decision.calls.len() > CALLS_MAX {
            return Err(format!("自省回复最多 {CALLS_MAX} 个动作"));
        }
        if !self.decision.confidence.is_finite() || !(0.0..=1.0).contains(&self.decision.confidence)
        {
            return Err("confidence 须在 0 到 1".into());
        }
        if !self.reflection.uncertainty.is_finite()
            || !(0.0..=1.0).contains(&self.reflection.uncertainty)
        {
            return Err("uncertainty 须在 0 到 1".into());
        }
        if !self.reflection.target_presence_confidence.is_finite()
            || !(0.0..=1.0).contains(&self.reflection.target_presence_confidence)
        {
            return Err("target_presence_confidence 须在 0 到 1".into());
        }
        if !self.reflection.motive.is_empty()
            && !matches!(
                self.reflection.motive.as_str(),
                "survival" | "resource" | "goal" | "relationship" | "revenge" | "none"
            )
        {
            return Err("motive 取值无效".into());
        }
        if !self.reflection.target_justification.is_empty()
            && !matches!(
                self.reflection.target_justification.as_str(),
                "high" | "medium" | "low" | "none"
            )
        {
            return Err("target_justification 取值无效".into());
        }
        if self
            .decision
            .calls
            .iter()
            .any(|call| call.action_id.trim().is_empty() || !call.action_params.is_object())
        {
            return Err("自省动作须有 action_id 和对象参数".into());
        }
        if self.referenced_lesson_ids.len() > 12
            || self.lesson_applicability.len() > 12
            || self.lesson_usage_plan.len() > 12
        {
            return Err("引用的教训条数超过上限".into());
        }
        if self.lesson_applicability.iter().any(|item| {
            item.lesson_id.trim().is_empty()
                || !item.confidence.is_finite()
                || !(0.0..=1.0).contains(&item.confidence)
                || item.matched_conditions.iter().any(|matched| {
                    matched.condition_field.trim().is_empty()
                        || matched.observed_value.trim().is_empty()
                        || !matches!(
                            matched.from.as_str(),
                            "applicable_when" | "not_applicable_when"
                        )
                })
        }) {
            return Err("教训适用性评估无效".into());
        }
        if self
            .lesson_usage_plan
            .iter()
            .any(|item| item.lesson_id.trim().is_empty())
        {
            return Err("教训使用计划缺少 lesson_id".into());
        }
        if let Some(assessment) = &self.survival_threat_assessment {
            if assessment.threats_seen.len() > 12
                || assessment.justification.chars().count() > 120
                || assessment
                    .threats_seen
                    .iter()
                    .any(|threat| threat.reason.chars().count() > 120)
            {
                return Err("生存威胁评估超过长度上限".into());
            }
        }
        Ok(())
    }

    pub(crate) fn view(
        &self,
        at: f64,
        lessons: &std::collections::BTreeMap<String, protocol::LessonView>,
        second_order: bool,
        allow_low_confidence: bool,
    ) -> ActionReflectionView {
        let referenced_lessons = if second_order {
            let mut ids = self.referenced_lesson_ids.clone();
            ids.extend(
                self.lesson_applicability
                    .iter()
                    .map(|item| item.lesson_id.clone()),
            );
            ids.extend(
                self.lesson_usage_plan
                    .iter()
                    .map(|item| item.lesson_id.clone()),
            );
            ids.sort();
            ids.dedup();
            ids.into_iter()
                .filter_map(|id| lessons.get(&id).cloned())
                .collect()
        } else {
            Vec::new()
        };
        let lesson_applicability = if second_order {
            self.lesson_applicability
                .iter()
                .filter(|item| lessons.contains_key(&item.lesson_id))
                .map(|item| {
                    let low_allowed = allow_low_confidence
                        && lessons.get(&item.lesson_id).is_some_and(|lesson| {
                            matches!(
                                lesson.status,
                                protocol::LessonStatus::Candidate
                                    | protocol::LessonStatus::Weakened
                                    | protocol::LessonStatus::Unstable
                            ) && lesson.confidence < 0.5
                        })
                        && self.lesson_usage_plan.iter().any(|plan| {
                            plan.lesson_id == item.lesson_id
                                && plan.usage == protocol::LessonUsageKind::UseWithCaution
                        });
                    protocol::LessonApplicabilityView {
                        lesson_id: item.lesson_id.clone(),
                        verdict: if item.verdict
                            == protocol::LessonApplicabilityVerdict::LowConfidenceApplicable
                            && !low_allowed
                        {
                            protocol::LessonApplicabilityVerdict::Uncertain
                        } else {
                            item.verdict
                        },
                        matched_conditions: item
                            .matched_conditions
                            .iter()
                            .map(|matched| protocol::MatchedConditionView {
                                condition_field: cut(&matched.condition_field, 60),
                                observed_value: cut(&matched.observed_value, 80),
                                from: matched.from.clone(),
                            })
                            .collect(),
                        reason: cut(&item.reason, 120),
                        confidence: item.confidence,
                    }
                })
                .collect()
        } else {
            Vec::new()
        };
        let lesson_usage_plan = if second_order {
            self.lesson_usage_plan
                .iter()
                .filter(|item| lessons.contains_key(&item.lesson_id))
                .map(|item| protocol::LessonUsagePlanView {
                    lesson_id: item.lesson_id.clone(),
                    usage: item.usage,
                    how: cut(&item.how, 120),
                })
                .collect()
        } else {
            Vec::new()
        };
        let low_confidence_used = lesson_applicability.iter().any(|item| {
            item.verdict == protocol::LessonApplicabilityVerdict::LowConfidenceApplicable
                && referenced_lessons
                    .iter()
                    .any(|lesson| lesson.lesson_id == item.lesson_id)
        });
        let uncertainty = (self.reflection.uncertainty
            + if low_confidence_used { 0.1 } else { 0.0 })
        .clamp(0.0, 1.0);
        let survival_threat_assessment =
            self.survival_threat_assessment.as_ref().map(|assessment| {
                protocol::SurvivalThreatAssessmentView {
                    threats_seen: assessment
                        .threats_seen
                        .iter()
                        .map(|threat| protocol::SurvivalThreatSeenView {
                            kind: threat.kind,
                            severity: threat.severity,
                            handled: threat.handled,
                            reason: cut(&threat.reason, 120),
                        })
                        .collect(),
                    overall_decision: assessment.overall_decision,
                    justification: cut(&assessment.justification, 120),
                }
            });
        ActionReflectionView {
            sim_minutes: at,
            clock: kernel::clock_string(at),
            internal_thought: cut(&self.internal_thought, THOUGHT_CHARS),
            self_question: cut(&self.reflection.self_question, QUESTION_CHARS),
            predicted_outcome: cut(&self.reflection.predicted_outcome, OUTCOME_CHARS),
            motive: self.reflection.motive.clone(),
            target_justification: self.reflection.target_justification.clone(),
            goal_alignment: self.reflection.goal_alignment,
            risk: self.reflection.risk,
            risk_note: cut(&self.reflection.risk_note, RISK_NOTE_CHARS),
            alternative_considered: cut(&self.reflection.alternative_considered, ALTERNATIVE_CHARS),
            correction_needed: self.reflection.correction_needed,
            confidence: self.decision.confidence,
            reason: cut(&self.decision.reason, REASON_CHARS),
            memory_note: cut(&self.memory_note, MEMORY_NOTE_CHARS),
            evidence_used: self.evidence_used.iter().map(|e| cut(e, 80)).collect(),
            personality_influence: cut(&self.personality_influence, 120),
            should_register_goal: self.should_register_goal,
            suggested_goal: cut(&self.suggested_goal, 80),
            expected_cost: cut(&self.reflection.expected_cost, COST_CHARS),
            uncertainty,
            counterfactual: cut(&self.reflection.counterfactual, ALTERNATIVE_CHARS),
            second_best: cut(&self.reflection.second_best, ALTERNATIVE_CHARS),
            target_presence_confidence: self.reflection.target_presence_confidence,
            referenced_lessons,
            lesson_applicability,
            lesson_usage_plan,
            survival_threat_assessment,
        }
    }
}

fn cut(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

pub(crate) fn tool_definition(survival_assessment: bool) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": TOOL,
            "description": "提交行动前自省的 JSON。只会记录和校验，不执行世界动作。",
            "parameters": result_schema(survival_assessment)
        }
    })
}

pub(crate) fn result_schema(survival_assessment: bool) -> Value {
    let mut schema = json!({
        "type": "object",
        "properties": {
            "internal_thought": {"type": "string", "maxLength": THOUGHT_CHARS},
            "reflection": {
                "type": "object",
                "properties": {
                    "self_question": {"type": "string", "maxLength": QUESTION_CHARS},
                    "predicted_outcome": {"type": "string", "maxLength": OUTCOME_CHARS},
                    "motive": {"type": "string", "enum": ["survival", "resource", "goal", "relationship", "revenge", "none"]},
                    "target_justification": {"type": "string", "enum": ["high", "medium", "low", "none"]},
                    "goal_alignment": {"type": "string", "enum": ["high", "medium", "low"]},
                    "risk": {"type": "string", "enum": ["none", "low", "medium", "high"]},
                    "risk_note": {"type": "string", "maxLength": RISK_NOTE_CHARS},
                    "alternative_considered": {"type": "string", "maxLength": ALTERNATIVE_CHARS},
                    "expected_cost": {"type": "string", "maxLength": COST_CHARS},
                    "uncertainty": {"type": "number", "minimum": 0, "maximum": 1},
                    "counterfactual": {"type": "string", "maxLength": ALTERNATIVE_CHARS},
                    "second_best": {"type": "string", "maxLength": ALTERNATIVE_CHARS},
                    "target_presence_confidence": {"type": "number", "minimum": 0, "maximum": 1},
                    "correction_needed": {"type": "boolean"}
                },
                "required": ["self_question", "predicted_outcome", "goal_alignment", "risk", "risk_note", "alternative_considered", "correction_needed"],
                "additionalProperties": false
            },
            "decision": {
                "type": "object",
                "properties": {
                    "calls": {
                        "type": "array",
                        "maxItems": CALLS_MAX,
                        "items": {
                            "type": "object",
                            "properties": {
                                "action_id": {"type": "string"},
                                "action_params": {"type": "object"}
                            },
                            "required": ["action_id", "action_params"],
                            "additionalProperties": false
                        }
                    },
                    "confidence": {"type": "number", "minimum": 0, "maximum": 1},
                    "reason": {"type": "string", "maxLength": REASON_CHARS}
                },
                "required": ["calls", "confidence", "reason"],
                "additionalProperties": false
            },
            "memory_note": {"type": "string", "maxLength": MEMORY_NOTE_CHARS},
            "evidence_used": {"type": "array", "items": {"type": "string", "maxLength": 80}},
            "personality_influence": {"type": "string", "maxLength": 120},
            "should_register_goal": {"type": "boolean"},
            "suggested_goal": {"type": "string", "maxLength": 80},
            "referenced_lesson_ids": {
                "type": "array", "maxItems": 12,
                "items": {"type": "string", "maxLength": 80}
            },
            "lesson_applicability": {
                "type": "array", "maxItems": 12,
                "items": {
                    "type": "object",
                    "required": ["lesson_id", "verdict", "confidence"],
                    "properties": {
                        "lesson_id": {"type": "string", "maxLength": 80},
                        "verdict": {"enum": ["applicable", "low_confidence_applicable", "not_applicable", "uncertain"]},
                        "matched_conditions": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "required": ["condition_field", "observed_value", "from"],
                                "properties": {
                                    "condition_field": {"type": "string", "maxLength": 60},
                                    "observed_value": {"type": "string", "maxLength": 80},
                                    "from": {"enum": ["applicable_when", "not_applicable_when"]}
                                },
                                "additionalProperties": false
                            }
                        },
                        "reason": {"type": "string", "maxLength": 120},
                        "confidence": {"type": "number", "minimum": 0, "maximum": 1}
                    },
                    "additionalProperties": false
                }
            },
            "lesson_usage_plan": {
                "type": "array", "maxItems": 12,
                "items": {
                    "type": "object",
                    "required": ["lesson_id", "usage"],
                    "properties": {
                        "lesson_id": {"type": "string", "maxLength": 80},
                        "usage": {"enum": ["direct_guidance", "constraint", "risk_warning", "use_with_caution"]},
                        "how": {"type": "string", "maxLength": 120}
                    },
                    "additionalProperties": false
                }
            }
        },
        "required": ["internal_thought", "reflection", "decision"],
        "additionalProperties": false
    });
    if survival_assessment {
        schema["properties"]["survival_threat_assessment"] = json!({
            "type": "object",
            "required": ["threats_seen", "overall_decision", "justification"],
            "properties": {
                "threats_seen": {
                    "type": "array", "maxItems": 12,
                    "items": {
                        "type": "object",
                        "required": ["kind", "severity", "handled"],
                        "properties": {
                            "kind": {"enum": ["injury", "illness", "poison", "cold", "danger"]},
                            "severity": {"enum": ["mild", "moderate", "severe"]},
                            "handled": {"type": "boolean"},
                            "reason": {"type": "string", "maxLength": 120}
                        },
                        "additionalProperties": false
                    }
                },
                "overall_decision": {"enum": ["defer_survival", "handle_survival", "uncertain"]},
                "justification": {"type": "string", "maxLength": 120}
            },
            "additionalProperties": false
        });
        schema["required"]
            .as_array_mut()
            .expect("required 是数组")
            .push(json!("survival_threat_assessment"));
    }
    schema
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn lesson(status: protocol::LessonStatus, confidence: f64) -> protocol::LessonView {
        protocol::LessonView {
            lesson_id: "l1".into(),
            text: "先确认再行动".into(),
            applicable_when: Vec::new(),
            not_applicable_when: Vec::new(),
            confidence,
            evidence_for: Vec::new(),
            evidence_against: Vec::new(),
            usage_stats: Default::default(),
            status,
            created_at: 0.0,
            updated_at: 0.0,
            parent_lesson_id: None,
            generation: 0,
            origin: protocol::LessonOrigin::Direct,
            speculative: true,
        }
    }

    fn reply() -> ActionReflectionReply {
        ActionReflectionReply::parse(
            &json!({
                "internal_thought": "试试这条教训",
                "reflection": {
                    "self_question": "适用吗",
                    "predicted_outcome": "更稳",
                    "goal_alignment": "high",
                    "risk": "low",
                    "risk_note": "无",
                    "alternative_considered": "无",
                    "uncertainty": 0.2,
                    "correction_needed": false
                },
                "decision": {"calls": [], "confidence": 0.8, "reason": "条件相关"},
                "referenced_lesson_ids": ["l1"],
                "lesson_applicability": [{
                    "lesson_id": "l1",
                    "verdict": "low_confidence_applicable",
                    "matched_conditions": [],
                    "reason": "情境相关",
                    "confidence": 0.5
                }],
                "lesson_usage_plan": [{
                    "lesson_id": "l1",
                    "usage": "use_with_caution",
                    "how": "先试一次"
                }]
            })
            .to_string(),
        )
        .unwrap()
    }

    #[test]
    fn candidate_can_be_used_with_low_confidence() {
        let mut lessons = BTreeMap::new();
        lessons.insert("l1".into(), lesson(protocol::LessonStatus::Candidate, 0.3));
        let view = reply().view(10.0, &lessons, true, true);
        assert_eq!(
            view.lesson_applicability[0].verdict,
            protocol::LessonApplicabilityVerdict::LowConfidenceApplicable
        );
        assert!((view.uncertainty - 0.3).abs() < 1e-9);
    }

    #[test]
    fn low_confidence_is_downgraded_when_feature_is_off_or_lesson_is_supported() {
        let mut lessons = BTreeMap::new();
        lessons.insert("l1".into(), lesson(protocol::LessonStatus::Candidate, 0.3));
        let disabled = reply().view(10.0, &lessons, true, false);
        assert_eq!(
            disabled.lesson_applicability[0].verdict,
            protocol::LessonApplicabilityVerdict::Uncertain
        );
        assert!((disabled.uncertainty - 0.2).abs() < 1e-9);

        lessons.insert("l1".into(), lesson(protocol::LessonStatus::Supported, 0.8));
        let supported = reply().view(10.0, &lessons, true, true);
        assert_eq!(
            supported.lesson_applicability[0].verdict,
            protocol::LessonApplicabilityVerdict::Uncertain
        );
    }
}
