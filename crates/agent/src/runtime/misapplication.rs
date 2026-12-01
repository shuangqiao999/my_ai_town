use crate::{growth::OutcomeRecordV2, prompts};
use protocol::{
    ActionReflectionView, LessonApplicabilityVerdict, LessonEffect, LessonUsageKind,
    MisapplicationSignalView, MisapplicationSource,
};
use std::collections::BTreeMap;

pub(super) fn detect(
    pre: &ActionReflectionView,
    outcome: &OutcomeRecordV2,
    lessons: &BTreeMap<String, protocol::LessonView>,
) -> Vec<MisapplicationSignalView> {
    let mut found: BTreeMap<String, (u8, MisapplicationSignalView)> = BTreeMap::new();

    if let Some(signal) = &outcome.misapplication_signal {
        if signal.is_misapplication {
            if let Some(id) = signal
                .misapplied_lesson_id
                .as_deref()
                .filter(|id| lessons.contains_key(*id))
            {
                publish(
                    &mut found,
                    id,
                    0,
                    MisapplicationSignalView {
                        is_misapplication: true,
                        source: MisapplicationSource::Explicit,
                        misapplied_lesson_id: Some(id.into()),
                        why_misapplied: signal.why_misapplied,
                        detail: cut(&signal.detail, 120),
                    },
                );
            }
        }
    }

    if let Some(failure) = &outcome.failure_attribution {
        if failure.kind == protocol::FailureAttributionKind::LessonMisapplication {
            if let Some(id) = failure
                .lesson_id
                .as_deref()
                .filter(|id| lessons.contains_key(*id))
            {
                publish(
                    &mut found,
                    id,
                    1,
                    MisapplicationSignalView {
                        is_misapplication: true,
                        source: MisapplicationSource::FailureAttribution,
                        misapplied_lesson_id: Some(id.into()),
                        why_misapplied: None,
                        detail: cut(&failure.explanation, 120),
                    },
                );
            }
        }
    }

    let referenced = |id: &str| {
        pre.referenced_lessons
            .iter()
            .any(|lesson| lesson.lesson_id == id)
    };
    let applicable = |id: &str| {
        pre.lesson_applicability.iter().any(|item| {
            item.lesson_id == id
                && matches!(
                    item.verdict,
                    LessonApplicabilityVerdict::Applicable
                        | LessonApplicabilityVerdict::LowConfidenceApplicable
                )
        })
    };

    for effect in &outcome.lesson_effectiveness {
        if effect.effect == LessonEffect::Harmful
            && referenced(&effect.lesson_id)
            && applicable(&effect.lesson_id)
        {
            publish(
                &mut found,
                &effect.lesson_id,
                2,
                MisapplicationSignalView {
                    is_misapplication: true,
                    source: MisapplicationSource::HarmfulEffect,
                    misapplied_lesson_id: Some(effect.lesson_id.clone()),
                    why_misapplied: None,
                    detail: cut(
                        if effect.reason.trim().is_empty() {
                            prompts::MISAPPLICATION_HARMFUL_DETAIL
                        } else {
                            &effect.reason
                        },
                        120,
                    ),
                },
            );
        }
    }

    for item in &pre.lesson_applicability {
        if !matches!(
            item.verdict,
            LessonApplicabilityVerdict::NotApplicable | LessonApplicabilityVerdict::Uncertain
        ) {
            continue;
        }
        let used = pre.lesson_usage_plan.iter().any(|plan| {
            plan.lesson_id == item.lesson_id
                && matches!(
                    plan.usage,
                    LessonUsageKind::DirectGuidance | LessonUsageKind::Constraint
                )
        });
        if used && referenced(&item.lesson_id) && lessons.contains_key(&item.lesson_id) {
            publish(
                &mut found,
                &item.lesson_id,
                3,
                MisapplicationSignalView {
                    is_misapplication: true,
                    source: MisapplicationSource::PreContradiction,
                    misapplied_lesson_id: Some(item.lesson_id.clone()),
                    why_misapplied: None,
                    detail: prompts::MISAPPLICATION_PRE_CONTRADICTION_DETAIL.into(),
                },
            );
        }
    }

    let mut signals: Vec<_> = found.into_values().map(|(_, signal)| signal).collect();
    signals.sort_by(|a, b| a.misapplied_lesson_id.cmp(&b.misapplied_lesson_id));
    signals
}

fn publish(
    found: &mut BTreeMap<String, (u8, MisapplicationSignalView)>,
    lesson_id: &str,
    priority: u8,
    signal: MisapplicationSignalView,
) {
    match found.get(lesson_id) {
        Some((current, _)) if *current <= priority => {}
        _ => {
            found.insert(lesson_id.into(), (priority, signal));
        }
    }
}

fn cut(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::growth::{
        FailureAttributionInput, LessonEffectivenessInput, MisapplicationSignalInput,
        OutcomeRecordV2,
    };
    use protocol::{
        ActionReflectionView, LessonApplicabilityView, LessonEffect, LessonUsagePlanView,
    };
    use std::collections::BTreeMap;

    fn pre(verdict: LessonApplicabilityVerdict, usage: LessonUsageKind) -> ActionReflectionView {
        ActionReflectionView {
            sim_minutes: 0.0,
            clock: String::new(),
            internal_thought: String::new(),
            self_question: String::new(),
            predicted_outcome: String::new(),
            motive: String::new(),
            target_justification: String::new(),
            goal_alignment: protocol::ReflectionGoalAlignment::High,
            risk: protocol::ReflectionRisk::Low,
            risk_note: String::new(),
            alternative_considered: String::new(),
            correction_needed: false,
            confidence: 0.8,
            reason: String::new(),
            memory_note: String::new(),
            evidence_used: Vec::new(),
            personality_influence: String::new(),
            should_register_goal: false,
            suggested_goal: String::new(),
            expected_cost: String::new(),
            uncertainty: 0.0,
            counterfactual: String::new(),
            second_best: String::new(),
            target_presence_confidence: 0.0,
            referenced_lessons: vec![lesson("l1")],
            lesson_applicability: vec![LessonApplicabilityView {
                lesson_id: "l1".into(),
                verdict,
                matched_conditions: Vec::new(),
                reason: String::new(),
                confidence: 0.8,
            }],
            lesson_usage_plan: vec![LessonUsagePlanView {
                lesson_id: "l1".into(),
                usage,
                how: String::new(),
            }],
            survival_threat_assessment: None,
        }
    }

    fn lesson(id: &str) -> protocol::LessonView {
        protocol::LessonView {
            lesson_id: id.into(),
            text: "旧经验".into(),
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
        }
    }

    fn outcome(effects: Vec<LessonEffectivenessInput>) -> OutcomeRecordV2 {
        OutcomeRecordV2 {
            summary: String::new(),
            prediction_accuracy: protocol::PredictionAccuracy::Unknown,
            goal_progress: protocol::GoalProgress::Unknown,
            goal_note: String::new(),
            unexpected_effects: Vec::new(),
            lesson: String::new(),
            confidence_delta: 0.0,
            failure_attribution: Some(FailureAttributionInput {
                kind: protocol::FailureAttributionKind::LessonMisapplication,
                lesson_id: Some("l1".into()),
                explanation: "归因".into(),
            }),
            lesson_effectiveness: effects,
            misapplication_signal: Some(MisapplicationSignalInput {
                is_misapplication: true,
                misapplied_lesson_id: Some("l1".into()),
                why_misapplied: Some(protocol::MisapplicationReason::ConditionTooBroad),
                detail: "显式".into(),
            }),
        }
    }

    #[test]
    fn explicit_signal_wins_over_other_paths() {
        let lessons = BTreeMap::from([("l1".into(), lesson("l1"))]);
        let mut outcome = outcome(vec![LessonEffectivenessInput {
            lesson_id: "l1".into(),
            effect: LessonEffect::Harmful,
            reason: "有害".into(),
        }]);
        outcome.failure_attribution = Some(FailureAttributionInput {
            kind: protocol::FailureAttributionKind::LessonMisapplication,
            lesson_id: Some("l1".into()),
            explanation: "归因".into(),
        });
        let signals = detect(
            &pre(
                LessonApplicabilityVerdict::NotApplicable,
                LessonUsageKind::DirectGuidance,
            ),
            &outcome,
            &lessons,
        );
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].source, MisapplicationSource::Explicit);
    }

    #[test]
    fn harmful_effect_and_pre_contradiction_are_detected_without_explicit_signal() {
        let lessons = BTreeMap::from([("l1".into(), lesson("l1"))]);
        let mut outcome = outcome(vec![LessonEffectivenessInput {
            lesson_id: "l1".into(),
            effect: LessonEffect::Harmful,
            reason: "有害".into(),
        }]);
        outcome.misapplication_signal = None;
        outcome.failure_attribution = None;
        let signals = detect(
            &pre(
                LessonApplicabilityVerdict::Applicable,
                LessonUsageKind::DirectGuidance,
            ),
            &outcome,
            &lessons,
        );
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].source, MisapplicationSource::HarmfulEffect);
    }

    #[test]
    fn pre_contradiction_is_detected_even_without_a_harmful_effect() {
        let lessons = BTreeMap::from([("l1".into(), lesson("l1"))]);
        let mut outcome = outcome(Vec::new());
        outcome.misapplication_signal = None;
        outcome.failure_attribution = None;
        let signals = detect(
            &pre(
                LessonApplicabilityVerdict::NotApplicable,
                LessonUsageKind::DirectGuidance,
            ),
            &outcome,
            &lessons,
        );
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].source, MisapplicationSource::PreContradiction);
    }

    #[test]
    fn harmful_effect_on_unreferenced_lesson_is_not_misapplication() {
        let lessons = BTreeMap::from([("l1".into(), lesson("l1"))]);
        let mut p = pre(
            LessonApplicabilityVerdict::Applicable,
            LessonUsageKind::DirectGuidance,
        );
        p.referenced_lessons.clear();
        let mut outcome = outcome(vec![LessonEffectivenessInput {
            lesson_id: "l1".into(),
            effect: LessonEffect::Harmful,
            reason: "有害".into(),
        }]);
        outcome.misapplication_signal = None;
        outcome.failure_attribution = None;
        assert!(detect(&p, &outcome, &lessons).is_empty());
    }
}
