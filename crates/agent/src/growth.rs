//! 成长回路：行动后对照（Post-Action Review）与人格校准（Calibration）的协议与校验。
//! 只记录和微调倾向，不执行世界动作。
use protocol::{
    CalibrationRecordView, GoalProgress, OutcomeRecordView, PredictionAccuracy, RequestKind,
};
use serde::Deserialize;
use serde_json::{json, Value};

pub(crate) const POST_TOOL: &str = "submit_post_review";
pub(crate) const POST_V2_TOOL: &str = "submit_post_review_v2";
pub(crate) const CALIBRATION_TOOL: &str = "submit_calibration";
pub(crate) const CONSOLIDATION_V2_TOOL: &str = "submit_consolidation_v2";
pub(crate) const META_LEARNING_TOOL: &str = "submit_meta_learning";
pub(crate) const LESSON_LIFECYCLE_TOOL: &str = "submit_lesson_lifecycle";

/// 独立成长配置，由 host 从 config/growth.json 读入；不写入世界存档。
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GrowthRules {
    pub last_seen_staleness_minutes: f64,
    /// 每多少个整理周期运行一次教训生命周期审计。
    pub lesson_lifecycle_periods: u32,
    pub lesson_lifecycle_minutes: f64,
    /// 同一整理周期最多触发多少次元学习复盘。
    pub meta_learning_max_per_period: u32,
    /// Candidate 无第二证据、无反例时自动升级的等待分钟数。
    pub candidate_acceleration_minutes: f64,
    /// “该用未用”弱信号进入校准/整理题面的最少累积次数。
    pub unapplied_signal_min_count: u32,
    /// 未应用信号进入元学习题面的更高阈值（需伴随失败/停滞证据）。
    pub unapplied_signal_meta_min_count: u32,
}

impl Default for GrowthRules {
    fn default() -> Self {
        Self {
            last_seen_staleness_minutes: 60.0,
            lesson_lifecycle_periods: 3,
            lesson_lifecycle_minutes: 1440.0,
            meta_learning_max_per_period: 3,
            candidate_acceleration_minutes: 300.0,
            unapplied_signal_min_count: 2,
            unapplied_signal_meta_min_count: 3,
        }
    }
}

impl GrowthRules {
    pub fn validate(&self) -> Result<(), String> {
        if !self.last_seen_staleness_minutes.is_finite() || self.last_seen_staleness_minutes <= 0.0
        {
            return Err("last_seen_staleness_minutes 必须是正数".into());
        }
        if !self.lesson_lifecycle_minutes.is_finite() || self.lesson_lifecycle_minutes <= 0.0 {
            return Err("lesson_lifecycle_minutes 必须是正数".into());
        }
        if self.lesson_lifecycle_periods == 0 || self.meta_learning_max_per_period == 0 {
            return Err(
                "lesson_lifecycle_periods 和 meta_learning_max_per_period 必须大于 0".into(),
            );
        }
        if !self.candidate_acceleration_minutes.is_finite()
            || self.candidate_acceleration_minutes <= 0.0
        {
            return Err("candidate_acceleration_minutes 必须是正数".into());
        }
        if self.unapplied_signal_min_count == 0
            || self.unapplied_signal_meta_min_count == 0
            || self.unapplied_signal_meta_min_count < self.unapplied_signal_min_count
        {
            return Err(
                "unapplied_signal_min_count 必须大于 0，且 unapplied_signal_meta_min_count 不低于它"
                    .into(),
            );
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PostActionReviewReply {
    pub outcome_record: OutcomeRecord,
    pub memory_candidate: MemoryCandidate,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OutcomeRecord {
    pub summary: String,
    pub prediction_accuracy: PredictionAccuracy,
    pub goal_progress: GoalProgress,
    pub goal_note: String,
    #[serde(default)]
    pub unexpected_effects: Vec<String>,
    #[serde(default)]
    pub lesson: String,
    pub confidence_delta: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PostActionReviewV2Reply {
    pub outcome_record: OutcomeRecordV2,
    pub memory_candidate: MemoryCandidate,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OutcomeRecordV2 {
    pub summary: String,
    pub prediction_accuracy: PredictionAccuracy,
    pub goal_progress: GoalProgress,
    pub goal_note: String,
    #[serde(default)]
    pub unexpected_effects: Vec<String>,
    #[serde(default)]
    pub lesson: String,
    pub confidence_delta: f64,
    #[serde(default)]
    pub failure_attribution: Option<FailureAttributionInput>,
    #[serde(default)]
    pub lesson_effectiveness: Vec<LessonEffectivenessInput>,
    #[serde(default)]
    pub misapplication_signal: Option<MisapplicationSignalInput>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FailureAttributionInput {
    pub kind: protocol::FailureAttributionKind,
    #[serde(default)]
    pub lesson_id: Option<String>,
    #[serde(default)]
    pub explanation: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LessonEffectivenessInput {
    pub lesson_id: String,
    pub effect: protocol::LessonEffect,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MisapplicationSignalInput {
    pub is_misapplication: bool,
    #[serde(default)]
    pub misapplied_lesson_id: Option<String>,
    #[serde(default)]
    pub why_misapplied: Option<protocol::MisapplicationReason>,
    #[serde(default)]
    pub detail: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MetaLearningReply {
    pub meta_learning_record: MetaLearningRecord,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MetaLearningRecord {
    pub original_lesson_id: String,
    pub diagnosis: String,
    pub detail: String,
    #[serde(default)]
    pub evidence: Vec<String>,
    pub revision: protocol::LessonRevisionView,
    #[serde(default)]
    pub meta_lesson: Option<LessonInput>,
    #[serde(default)]
    pub perception_note: String,
    #[serde(default)]
    pub meta_unstable: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConsolidationV2Reply {
    pub consolidation_record: ConsolidationV2Record,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConsolidationV2Record {
    pub period_summary: String,
    #[serde(default)]
    pub new_lessons: Vec<LessonInput>,
    #[serde(default)]
    pub lesson_revisions: Vec<protocol::LessonRevisionView>,
    #[serde(default)]
    pub meta_lessons: Vec<LessonInput>,
    #[serde(default)]
    pub usage_updates: Vec<protocol::LessonUsageUpdateView>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LessonLifecycleReply {
    pub lifecycle_record: LessonLifecycleRecord,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LessonLifecycleRecord {
    pub period_summary: String,
    #[serde(default)]
    pub transitions: Vec<LessonTransition>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LessonTransition {
    pub lesson_id: String,
    pub to_status: protocol::LessonStatus,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub evidence: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LessonInput {
    pub lesson_id: String,
    pub text: String,
    #[serde(default)]
    pub applicable_when: Vec<protocol::LessonConditionView>,
    #[serde(default)]
    pub not_applicable_when: Vec<protocol::LessonConditionView>,
    pub confidence: f64,
    #[serde(default)]
    pub parent_lesson_id: Option<String>,
    #[serde(default)]
    pub generation: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MemoryCandidate {
    pub text: String,
    pub importance: f64,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CalibrationReply {
    pub calibration_record: CalibrationRecord,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CalibrationRecord {
    pub summary: String,
    #[serde(default)]
    pub adjustments: Vec<Adjustment>,
    #[serde(default)]
    pub personality_note: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Adjustment {
    pub dimension: CalibrationDimension,
    pub delta: f64,
    #[allow(dead_code)]
    pub reason: String,
    #[allow(dead_code)]
    pub evidence: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CalibrationDimension {
    Caution,
    TrustBaseline,
    Exploration,
    SocialInitiative,
    ReflectionConfidence,
}

impl CalibrationDimension {
    fn as_str(self) -> &'static str {
        match self {
            Self::Caution => "caution",
            Self::TrustBaseline => "trust_baseline",
            Self::Exploration => "exploration",
            Self::SocialInitiative => "social_initiative",
            Self::ReflectionConfidence => "reflection_confidence",
        }
    }
}

fn cut(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

impl PostActionReviewReply {
    pub(crate) fn parse(content: &str) -> Result<Self, String> {
        parse_json(content)
    }
    pub(crate) fn validate(&self) -> Result<(), String> {
        if !(0.0..=1.0).contains(&self.memory_candidate.importance)
            || !(-1.0..=1.0).contains(&self.outcome_record.confidence_delta)
        {
            return Err("importance 或 confidence_delta 超出范围".into());
        }
        Ok(())
    }
    pub(crate) fn outcome_view(&self, at: f64) -> OutcomeRecordView {
        OutcomeRecordView {
            sim_minutes: at,
            clock: kernel::clock_string(at),
            summary: cut(&self.outcome_record.summary, 160),
            prediction_accuracy: self.outcome_record.prediction_accuracy,
            goal_progress: self.outcome_record.goal_progress,
            goal_note: cut(&self.outcome_record.goal_note, 120),
            unexpected_effects: self
                .outcome_record
                .unexpected_effects
                .iter()
                .map(|t| cut(t, 80))
                .collect(),
            lesson: cut(&self.outcome_record.lesson, 120),
            confidence_delta: self.outcome_record.confidence_delta,
            failure_attribution: None,
            lesson_effectiveness: Vec::new(),
            misapplication_signal: None,
        }
    }
}

impl PostActionReviewV2Reply {
    pub(crate) fn parse(content: &str) -> Result<Self, String> {
        parse_json(content)
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        if !(0.0..=1.0).contains(&self.memory_candidate.importance)
            || !(-1.0..=1.0).contains(&self.outcome_record.confidence_delta)
        {
            return Err("importance 或 confidence_delta 超出范围".into());
        }
        if self.outcome_record.lesson_effectiveness.len() > 6 {
            return Err("教训效果最多 6 条".into());
        }
        if self
            .outcome_record
            .lesson_effectiveness
            .iter()
            .any(|item| item.lesson_id.trim().is_empty())
        {
            return Err("教训效果缺少 lesson_id".into());
        }
        if let Some(signal) = &self.outcome_record.misapplication_signal {
            if signal.is_misapplication
                && signal
                    .misapplied_lesson_id
                    .as_deref()
                    .is_none_or(str::is_empty)
            {
                return Err("误用信号缺少 lesson_id".into());
            }
        }
        Ok(())
    }

    pub(crate) fn outcome_view(&self, at: f64) -> OutcomeRecordView {
        let record = &self.outcome_record;
        OutcomeRecordView {
            sim_minutes: at,
            clock: kernel::clock_string(at),
            summary: cut(&record.summary, 160),
            prediction_accuracy: record.prediction_accuracy,
            goal_progress: record.goal_progress,
            goal_note: cut(&record.goal_note, 120),
            unexpected_effects: record
                .unexpected_effects
                .iter()
                .map(|t| cut(t, 80))
                .collect(),
            lesson: cut(&record.lesson, 120),
            confidence_delta: record.confidence_delta,
            failure_attribution: record.failure_attribution.as_ref().map(|failure| {
                protocol::FailureAttributionView {
                    kind: failure.kind,
                    lesson_id: failure.lesson_id.clone().filter(|id| !id.is_empty()),
                    secondary_kind: None,
                    explanation: cut(&failure.explanation, 120),
                }
            }),
            lesson_effectiveness: record
                .lesson_effectiveness
                .iter()
                .map(|effect| protocol::LessonEffectivenessView {
                    lesson_id: effect.lesson_id.clone(),
                    effect: effect.effect,
                    reason: cut(&effect.reason, 120),
                })
                .collect(),
            misapplication_signal: record.misapplication_signal.as_ref().map(|signal| {
                protocol::MisapplicationSignalView {
                    is_misapplication: signal.is_misapplication,
                    source: protocol::MisapplicationSource::Explicit,
                    misapplied_lesson_id: signal
                        .misapplied_lesson_id
                        .clone()
                        .filter(|id| !id.is_empty()),
                    why_misapplied: signal.why_misapplied,
                    detail: cut(&signal.detail, 120),
                }
            }),
        }
    }
}

impl MetaLearningReply {
    pub(crate) fn parse(content: &str) -> Result<Self, String> {
        parse_json(content)
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        let record = &self.meta_learning_record;
        if record.original_lesson_id.trim().is_empty()
            || record.diagnosis.trim().is_empty()
            || record.revision.lesson_id != record.original_lesson_id
        {
            return Err("元学习记录缺少原教训或诊断".into());
        }
        if record.evidence.len() > 8
            || record.revision.evidence.len() > 8
            || record.revision.split_into.len() > 6
            || record.revision.merge_with.len() > 6
        {
            return Err("元学习证据或拆分条数超过上限".into());
        }
        if record
            .revision
            .new_confidence
            .is_some_and(|value| !value.is_finite() || !(0.0..=1.0).contains(&value))
        {
            return Err("修正后的把握须在 0 到 1".into());
        }
        check_conditions(&record.revision.new_applicable_when)?;
        check_conditions(&record.revision.new_not_applicable_when)?;
        if let Some(lesson) = &record.meta_lesson {
            lesson.validate()?;
        }
        Ok(())
    }

    pub(crate) fn view(&self, at: f64) -> protocol::MetaLearningRecordView {
        let record = &self.meta_learning_record;
        protocol::MetaLearningRecordView {
            sim_minutes: at,
            clock: kernel::clock_string(at),
            original_lesson_id: record.original_lesson_id.clone(),
            diagnosis: cut(&record.diagnosis, 120),
            detail: cut(&record.detail, 240),
            evidence: record.evidence.iter().map(|item| cut(item, 100)).collect(),
            revision: record.revision.clone(),
            meta_lesson: record.meta_lesson.as_ref().map(|lesson| lesson.view(at)),
            perception_note: cut(&record.perception_note, 160),
            meta_unstable: record.meta_unstable,
        }
    }
}

impl ConsolidationV2Reply {
    pub(crate) fn parse(content: &str) -> Result<Self, String> {
        parse_json(content)
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        let record = &self.consolidation_record;
        if record.period_summary.trim().is_empty()
            || record.period_summary.chars().count() > 240
            || record.new_lessons.len() > 8
            || record.meta_lessons.len() > 8
            || record.lesson_revisions.len() > 8
            || record.usage_updates.len() > 12
        {
            return Err("整理记录摘要或条数无效".into());
        }
        for lesson in record.new_lessons.iter().chain(&record.meta_lessons) {
            lesson.validate()?;
        }
        let mut ids = std::collections::BTreeSet::new();
        for lesson in &record.new_lessons {
            if !ids.insert(&lesson.lesson_id) {
                return Err("新教训编号重复".into());
            }
        }
        for revision in &record.lesson_revisions {
            if revision.lesson_id.trim().is_empty()
                || revision.rationale.chars().count() > 160
                || revision.evidence.len() > 8
                || revision.split_into.len() > 6
                || revision.merge_with.len() > 6
            {
                return Err("教训修正无效".into());
            }
            if revision
                .new_confidence
                .is_some_and(|value| !value.is_finite() || !(0.0..=1.0).contains(&value))
            {
                return Err("修正后的把握须在 0 到 1".into());
            }
            check_conditions(&revision.new_applicable_when)?;
            check_conditions(&revision.new_not_applicable_when)?;
        }
        if record.usage_updates.iter().any(|update| {
            update.lesson_id.trim().is_empty()
                || update.helpful > 1000
                || update.neutral > 1000
                || update.harmful > 1000
        }) {
            return Err("教训使用统计无效".into());
        }
        Ok(())
    }

    /// 宽松解析：把旧 `lessons`、超长摘要、缺失数组和单条坏项收敛成可写回的记录。
    /// 语义仍由后续写入校验把关；这里只负责不因为一处格式差异丢掉整轮经验。
    pub(crate) fn parse_lenient(content: &str) -> Result<Self, String> {
        let value: Value = parse_json(content)?;
        let root = value.get("consolidation_record").cloned().unwrap_or(value);
        let object = root
            .as_object()
            .ok_or_else(|| "整理结果不是 JSON 对象".to_string())?;
        let summary = object
            .get("period_summary")
            .or_else(|| object.get("summary"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .chars()
            .take(240)
            .collect::<String>();
        let summary = if summary.is_empty() {
            "结构化整理（模型未给出摘要）".into()
        } else {
            summary
        };
        let mut new_lessons = lenient_lessons(object.get("new_lessons"));
        if new_lessons.is_empty() {
            new_lessons = lenient_lessons(object.get("lessons"));
        }
        Ok(Self {
            consolidation_record: ConsolidationV2Record {
                period_summary: summary,
                new_lessons,
                lesson_revisions: lenient_revisions(object.get("lesson_revisions")),
                meta_lessons: lenient_lessons(object.get("meta_lessons")),
                usage_updates: lenient_usage_updates(object.get("usage_updates")),
            },
        })
    }

    pub(crate) fn views(
        &self,
        at: f64,
    ) -> (
        Vec<protocol::LessonView>,
        Vec<protocol::LessonRevisionView>,
        Vec<protocol::LessonView>,
        Vec<protocol::LessonUsageUpdateView>,
    ) {
        let record = &self.consolidation_record;
        (
            record
                .new_lessons
                .iter()
                .map(|lesson| lesson.view(at))
                .collect(),
            record.lesson_revisions.clone(),
            record
                .meta_lessons
                .iter()
                .map(|lesson| lesson.view(at))
                .collect(),
            record.usage_updates.clone(),
        )
    }
}

impl LessonLifecycleReply {
    pub(crate) fn parse(content: &str) -> Result<Self, String> {
        parse_json(content)
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        let record = &self.lifecycle_record;
        if record.period_summary.trim().is_empty()
            || record.period_summary.chars().count() > 240
            || record.transitions.len() > 20
        {
            return Err("生命周期审计摘要或条数无效".into());
        }
        let mut ids = std::collections::BTreeSet::new();
        for transition in &record.transitions {
            if transition.lesson_id.trim().is_empty()
                || transition.reason.chars().count() > 160
                || transition.evidence.len() > 8
                || !ids.insert(&transition.lesson_id)
            {
                return Err("生命周期转换无效".into());
            }
        }
        Ok(())
    }
}

impl LessonInput {
    fn validate(&self) -> Result<(), String> {
        if self.lesson_id.trim().is_empty()
            || self.text.trim().is_empty()
            || self.text.chars().count() > 160
            || !self.confidence.is_finite()
            || !(0.0..=1.0).contains(&self.confidence)
        {
            return Err("元教训内容无效".into());
        }
        check_conditions(&self.applicable_when)?;
        check_conditions(&self.not_applicable_when)?;
        Ok(())
    }

    pub(crate) fn view(&self, at: f64) -> protocol::LessonView {
        protocol::LessonView {
            lesson_id: self.lesson_id.clone(),
            text: cut(&self.text, 160),
            applicable_when: self.applicable_when.clone(),
            not_applicable_when: self.not_applicable_when.clone(),
            confidence: self.confidence,
            evidence_for: Vec::new(),
            evidence_against: Vec::new(),
            usage_stats: Default::default(),
            status: protocol::LessonStatus::Candidate,
            created_at: at,
            updated_at: at,
            parent_lesson_id: self.parent_lesson_id.clone(),
            generation: self.generation,
            origin: protocol::LessonOrigin::Direct,
            speculative: false,
        }
    }
}

fn check_conditions(conditions: &[protocol::LessonConditionView]) -> Result<(), String> {
    if conditions.len() > 8
        || conditions
            .iter()
            .any(|condition| condition.field.trim().is_empty())
    {
        return Err("教训适用条件无效".into());
    }
    Ok(())
}

fn lenient_lessons(value: Option<&Value>) -> Vec<LessonInput> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let object = item.as_object()?;
            let text = ["text", "lesson", "content"]
                .iter()
                .find_map(|key| object.get(*key).and_then(Value::as_str))?
                .trim();
            if text.is_empty() {
                return None;
            }
            let lesson_id = ["lesson_id", "id"]
                .iter()
                .find_map(|key| object.get(*key).and_then(Value::as_str))
                .unwrap_or("")
                .trim()
                .chars()
                .take(80)
                .collect::<String>();
            Some(LessonInput {
                lesson_id,
                text: text.chars().take(160).collect(),
                applicable_when: lenient_conditions(object.get("applicable_when")),
                not_applicable_when: lenient_conditions(object.get("not_applicable_when")),
                confidence: object
                    .get("confidence")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.5)
                    .clamp(0.0, 1.0),
                parent_lesson_id: object
                    .get("parent_lesson_id")
                    .and_then(Value::as_str)
                    .map(|id| id.chars().take(80).collect())
                    .filter(|id: &String| !id.is_empty()),
                generation: object
                    .get("generation")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
                    .min(u32::MAX as u64) as u32,
            })
        })
        .take(8)
        .collect()
}

fn lenient_conditions(value: Option<&Value>) -> Vec<protocol::LessonConditionView> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| serde_json::from_value(item.clone()).ok())
        .filter(|condition: &protocol::LessonConditionView| !condition.field.trim().is_empty())
        .take(8)
        .collect()
}

fn lenient_revisions(value: Option<&Value>) -> Vec<protocol::LessonRevisionView> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            serde_json::from_value::<protocol::LessonRevisionView>(item.clone()).ok()
        })
        .filter_map(|mut revision| {
            revision.lesson_id = revision.lesson_id.trim().chars().take(80).collect();
            if revision.lesson_id.is_empty() {
                return None;
            }
            revision.rationale = cut(&revision.rationale, 160);
            revision.evidence.truncate(8);
            revision.split_into.truncate(6);
            revision.merge_with.truncate(6);
            revision.new_text = revision.new_text.map(|text| cut(&text, 160));
            revision.new_applicable_when.truncate(8);
            revision.new_not_applicable_when.truncate(8);
            if revision
                .new_confidence
                .is_some_and(|value| !value.is_finite())
            {
                revision.new_confidence = None;
            }
            Some(revision)
        })
        .take(8)
        .collect()
}

fn lenient_usage_updates(value: Option<&Value>) -> Vec<protocol::LessonUsageUpdateView> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let object = item.as_object()?;
            let lesson_id = object.get("lesson_id")?.as_str()?.trim();
            if lesson_id.is_empty() {
                return None;
            }
            Some(protocol::LessonUsageUpdateView {
                lesson_id: lesson_id.chars().take(80).collect(),
                helpful: lenient_count(object.get("helpful")),
                neutral: lenient_count(object.get("neutral")),
                harmful: lenient_count(object.get("harmful")),
                new_status: object
                    .get("new_status")
                    .cloned()
                    .and_then(|value| serde_json::from_value(value).ok()),
            })
        })
        .take(12)
        .collect()
}

fn lenient_count(value: Option<&Value>) -> u32 {
    value.and_then(Value::as_u64).unwrap_or(0).min(1000) as u32
}

impl CalibrationReply {
    pub(crate) fn parse(content: &str) -> Result<Self, String> {
        parse_json(content)
    }
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.calibration_record.adjustments.len() > 3 {
            return Err("校准最多 3 条调整".into());
        }
        for adj in &self.calibration_record.adjustments {
            if !(-0.1..=0.1).contains(&adj.delta) || !adj.delta.is_finite() {
                return Err("校准幅度须在 -0.1 到 0.1".into());
            }
        }
        Ok(())
    }
    pub(crate) fn view(&self, at: f64) -> CalibrationRecordView {
        CalibrationRecordView {
            sim_minutes: at,
            clock: kernel::clock_string(at),
            summary: cut(&self.calibration_record.summary, 160),
            adjustments: self
                .calibration_record
                .adjustments
                .iter()
                .map(|adjustment| protocol::CalibrationAdjustmentView {
                    dimension: adjustment.dimension.as_str().into(),
                    delta: adjustment.delta,
                    reason: cut(&adjustment.reason, 120),
                    evidence: cut(&adjustment.evidence, 120),
                })
                .collect(),
            personality_note: cut(&self.calibration_record.personality_note, 120),
        }
    }
}

fn parse_json<T: serde::de::DeserializeOwned>(content: &str) -> Result<T, String> {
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
    serde_json::from_str(text).map_err(|e| format!("回复不是有效 JSON：{e}"))
}

pub(crate) fn post_tool() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": POST_TOOL,
            "description": "提交行动后对照评估的 JSON。只记录，不执行世界动作。",
            "parameters": post_schema()
        }
    })
}

pub(crate) fn post_v2_tool() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": POST_V2_TOOL,
            "description": "提交行动后归因与教训效果评估的 JSON。只记录，不执行世界动作。",
            "parameters": post_v2_schema()
        }
    })
}

pub(crate) fn calibration_tool() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": CALIBRATION_TOOL,
            "description": "提交人格与策略校准的 JSON。只微调倾向参数，不执行世界动作。",
            "parameters": calibration_schema()
        }
    })
}

pub(crate) fn consolidation_v2_tool() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": CONSOLIDATION_V2_TOOL,
            "description": "提交结构化教训整理结果的 JSON。只更新教训库，不执行世界动作。",
            "parameters": consolidation_v2_schema()
        }
    })
}

pub(crate) fn lesson_lifecycle_tool() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": LESSON_LIFECYCLE_TOOL,
            "description": "提交教训生命周期审计结果的 JSON。只调整教训状态，不执行世界动作。",
            "parameters": lesson_lifecycle_schema()
        }
    })
}

pub(crate) fn meta_learning_tool() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": META_LEARNING_TOOL,
            "description": "提交教训误用诊断与修正的 JSON。只生成待整理修正，不执行世界动作。",
            "parameters": meta_learning_schema()
        }
    })
}

pub(crate) fn request_schema(kind: RequestKind) -> Value {
    match kind {
        RequestKind::PostActionReview => post_schema(),
        RequestKind::PostActionReviewV2 => post_v2_schema(),
        RequestKind::Calibration => calibration_schema(),
        RequestKind::MetaLearningReview => meta_learning_schema(),
        RequestKind::ConsolidationV2 => consolidation_v2_schema(),
        RequestKind::LessonLifecycle => lesson_lifecycle_schema(),
        _ => json!(false),
    }
}

fn post_schema() -> Value {
    json!({
        "type": "object",
        "required": ["outcome_record", "memory_candidate"],
        "properties": {
            "outcome_record": {
                "type": "object",
                "required": ["summary", "prediction_accuracy", "goal_progress", "goal_note", "unexpected_effects", "lesson", "confidence_delta"],
                "properties": {
                    "summary": {"type": "string", "maxLength": 160},
                    "prediction_accuracy": {"enum": ["accurate", "optimistic", "pessimistic", "unknown"]},
                    "goal_progress": {"enum": ["advanced", "stalled", "regressed", "unknown"]},
                    "goal_note": {"type": "string", "maxLength": 120},
                    "unexpected_effects": {"type": "array", "items": {"type": "string", "maxLength": 80}},
                    "lesson": {"type": "string", "maxLength": 120},
                    "confidence_delta": {"type": "number", "minimum": -1, "maximum": 1}
                },
                "additionalProperties": false
            },
            "memory_candidate": {
                "type": "object",
                "required": ["text", "importance", "tags"],
                "properties": {
                    "text": {"type": "string", "maxLength": 160},
                    "importance": {"type": "number", "minimum": 0, "maximum": 1},
                    "tags": {"type": "array", "items": {"enum": ["survival", "social", "goal", "risk", "identity", "skill"]}}
                },
                "additionalProperties": false
            }
        },
        "additionalProperties": false
    })
}

fn post_v2_schema() -> Value {
    json!({
        "type": "object",
        "required": ["outcome_record", "memory_candidate"],
        "properties": {
            "outcome_record": {
                "type": "object",
                "required": ["summary", "prediction_accuracy", "goal_progress", "goal_note", "unexpected_effects", "lesson", "confidence_delta", "failure_attribution", "lesson_effectiveness", "misapplication_signal"],
                "properties": {
                    "summary": {"type": "string", "maxLength": 160},
                    "prediction_accuracy": {"enum": ["accurate", "optimistic", "pessimistic", "unknown"]},
                    "goal_progress": {"enum": ["advanced", "stalled", "regressed", "unknown"]},
                    "goal_note": {"type": "string", "maxLength": 120},
                    "unexpected_effects": {"type": "array", "items": {"type": "string", "maxLength": 80}},
                    "lesson": {"type": "string", "maxLength": 120},
                    "confidence_delta": {"type": "number", "minimum": -1, "maximum": 1},
                    "failure_attribution": {
                        "type": ["object", "null"],
                        "properties": {
                            "kind": {"enum": ["none", "action_choice", "lesson_misapplication", "information_gap", "environment_change", "execution_error", "survival_neglect"]},
                            "lesson_id": {"type": ["string", "null"], "maxLength": 80},
                            "explanation": {"type": "string", "maxLength": 120}
                        },
                        "required": ["kind", "explanation"],
                        "additionalProperties": false
                    },
                    "lesson_effectiveness": {
                        "type": "array", "maxItems": 6,
                        "items": {
                            "type": "object",
                            "required": ["lesson_id", "effect", "reason"],
                            "properties": {
                                "lesson_id": {"type": "string", "maxLength": 80},
                                "effect": {"enum": ["helpful", "neutral", "harmful", "unknown"]},
                                "reason": {"type": "string", "maxLength": 120}
                            },
                            "additionalProperties": false
                        }
                    },
                    "misapplication_signal": {
                        "type": ["object", "null"],
                        "properties": {
                            "is_misapplication": {"type": "boolean"},
                            "misapplied_lesson_id": {"type": ["string", "null"], "maxLength": 80},
                            "why_misapplied": {"type": ["string", "null"], "enum": ["condition_too_broad", "condition_missed", "context_misread", "lesson_outdated", "lesson_overgeneralized", null]},
                            "detail": {"type": "string", "maxLength": 120}
                        },
                        "required": ["is_misapplication", "detail"],
                        "additionalProperties": false
                    }
                },
                "additionalProperties": false
            },
            "memory_candidate": {
                "type": "object",
                "required": ["text", "importance", "tags"],
                "properties": {
                    "text": {"type": "string", "maxLength": 160},
                    "importance": {"type": "number", "minimum": 0, "maximum": 1},
                    "tags": {"type": "array", "items": {"enum": ["survival", "social", "goal", "risk", "identity", "skill"]}}
                },
                "additionalProperties": false
            }
        },
        "additionalProperties": false
    })
}

fn lesson_condition_schema() -> Value {
    json!({
        "type": "object",
        "required": ["kind", "field", "operator", "value"],
        "properties": {
            "kind": {"enum": ["situation", "target_state", "self_state", "environment", "relationship"]},
            "field": {"type": "string", "maxLength": 60},
            "operator": {"enum": ["equal", "not_equal", "greater", "less", "in", "not_in"]},
            "value": {},
            "description": {"type": "string", "maxLength": 120}
        },
        "additionalProperties": false
    })
}

fn lesson_input_schema() -> Value {
    json!({
        "type": "object",
        "required": ["lesson_id", "text", "applicable_when", "not_applicable_when", "confidence", "generation"],
        "properties": {
            "lesson_id": {"type": "string", "maxLength": 80},
            "text": {"type": "string", "maxLength": 160},
            "applicable_when": {"type": "array", "maxItems": 8, "items": lesson_condition_schema()},
            "not_applicable_when": {"type": "array", "maxItems": 8, "items": lesson_condition_schema()},
            "confidence": {"type": "number", "minimum": 0, "maximum": 1},
            "parent_lesson_id": {"type": ["string", "null"], "maxLength": 80},
            "generation": {"type": "integer", "minimum": 0}
        },
        "additionalProperties": false
    })
}

fn revision_schema() -> Value {
    json!({
        "type": "object",
        "required": ["lesson_id", "action", "new_applicable_when", "new_not_applicable_when", "split_into", "merge_with", "rationale", "evidence"],
        "properties": {
            "lesson_id": {"type": "string", "maxLength": 80},
            "action": {"enum": ["refine", "split", "merge", "weaken", "retire", "no_change"]},
            "new_applicable_when": {"type": "array", "maxItems": 8, "items": lesson_condition_schema()},
            "new_not_applicable_when": {"type": "array", "maxItems": 8, "items": lesson_condition_schema()},
            "new_text": {"type": ["string", "null"], "maxLength": 160},
            "split_into": {"type": "array", "maxItems": 6, "items": {"type": "string", "maxLength": 160}},
            "merge_with": {"type": "array", "maxItems": 6, "items": {"type": "string", "maxLength": 80}},
            "new_confidence": {"type": ["number", "null"], "minimum": 0, "maximum": 1},
            "rationale": {"type": "string", "maxLength": 160},
            "evidence": {"type": "array", "maxItems": 8, "items": {"type": "string", "maxLength": 100}}
        },
        "additionalProperties": false
    })
}

fn meta_learning_schema() -> Value {
    json!({
        "type": "object",
        "required": ["meta_learning_record"],
        "properties": {
            "meta_learning_record": {
                "type": "object",
                "required": ["original_lesson_id", "diagnosis", "detail", "evidence", "revision", "perception_note", "meta_unstable"],
                "properties": {
                    "original_lesson_id": {"type": "string", "maxLength": 80},
                    "diagnosis": {"type": "string", "maxLength": 120},
                    "detail": {"type": "string", "maxLength": 240},
                    "evidence": {"type": "array", "maxItems": 8, "items": {"type": "string", "maxLength": 100}},
                    "revision": revision_schema(),
                    "meta_lesson": lesson_input_schema(),
                    "perception_note": {"type": "string", "maxLength": 160},
                    "meta_unstable": {"type": "boolean"}
                },
                "additionalProperties": false
            }
        },
        "additionalProperties": false
    })
}

fn usage_update_schema() -> Value {
    json!({
        "type": "object",
        "required": ["lesson_id", "helpful", "neutral", "harmful"],
        "properties": {
            "lesson_id": {"type": "string", "maxLength": 80},
            "helpful": {"type": "integer", "minimum": 0, "maximum": 1000},
            "neutral": {"type": "integer", "minimum": 0, "maximum": 1000},
            "harmful": {"type": "integer", "minimum": 0, "maximum": 1000},
            "new_status": {"enum": ["candidate", "supported", "weakened", "rejected", "retired", "unstable"]}
        },
        "additionalProperties": false
    })
}

fn consolidation_v2_schema() -> Value {
    json!({
        "type": "object",
        "required": ["consolidation_record"],
        "properties": {
            "consolidation_record": {
                "type": "object",
                "required": ["period_summary", "new_lessons", "lesson_revisions", "meta_lessons", "usage_updates"],
                "properties": {
                    "period_summary": {"type": "string", "maxLength": 240},
                    "new_lessons": {"type": "array", "maxItems": 8, "items": lesson_input_schema()},
                    "lesson_revisions": {"type": "array", "maxItems": 8, "items": revision_schema()},
                    "meta_lessons": {"type": "array", "maxItems": 8, "items": lesson_input_schema()},
                    "usage_updates": {"type": "array", "maxItems": 12, "items": usage_update_schema()}
                },
                "additionalProperties": false
            }
        },
        "additionalProperties": false
    })
}

fn lesson_lifecycle_schema() -> Value {
    json!({
        "type": "object",
        "required": ["lifecycle_record"],
        "properties": {
            "lifecycle_record": {
                "type": "object",
                "required": ["period_summary", "transitions"],
                "properties": {
                    "period_summary": {"type": "string", "maxLength": 240},
                    "transitions": {
                        "type": "array", "maxItems": 20,
                        "items": {
                            "type": "object",
                            "required": ["lesson_id", "to_status", "reason", "evidence"],
                            "properties": {
                                "lesson_id": {"type": "string", "maxLength": 80},
                                "to_status": {"enum": ["candidate", "supported", "weakened", "rejected", "retired", "unstable"]},
                                "reason": {"type": "string", "maxLength": 160},
                                "evidence": {"type": "array", "maxItems": 8, "items": {"type": "string", "maxLength": 100}}
                            },
                            "additionalProperties": false
                        }
                    }
                },
                "additionalProperties": false
            }
        },
        "additionalProperties": false
    })
}

fn calibration_schema() -> Value {
    json!({
        "type": "object",
        "required": ["calibration_record"],
        "properties": {
            "calibration_record": {
                "type": "object",
                "required": ["summary", "adjustments", "personality_note"],
                "properties": {
                    "summary": {"type": "string", "maxLength": 160},
                    "adjustments": {
                        "type": "array", "maxItems": 3,
                        "items": {
                            "type": "object",
                            "required": ["dimension", "delta", "reason", "evidence"],
                            "properties": {
                                "dimension": {"enum": ["caution", "trust_baseline", "exploration", "social_initiative", "reflection_confidence"]},
                                "delta": {"type": "number", "minimum": -0.1, "maximum": 0.1},
                                "reason": {"type": "string", "maxLength": 120},
                                "evidence": {"type": "string", "maxLength": 120}
                            },
                            "additionalProperties": false
                        }
                    },
                    "personality_note": {"type": "string", "maxLength": 120}
                },
                "additionalProperties": false
            }
        },
        "additionalProperties": false
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lenient_consolidation_accepts_legacy_lessons_and_long_summary() {
        let summary = "长摘要".repeat(120);
        let content = json!({
            "consolidation_record": {
                "period_summary": summary,
                "lessons": [
                    {"text": "沙滩没有物资，去码头找", "evidence": "搜遍沙滩", "confidence": 0.6, "tags": []}
                ],
                "usage_updates": [{"lesson_id": "l1", "helpful": 1, "neutral": 0, "harmful": 0}]
            }
        })
        .to_string();
        let reply = ConsolidationV2Reply::parse_lenient(&content).unwrap();
        let record = reply.consolidation_record;
        assert_eq!(record.period_summary.chars().count(), 240);
        assert_eq!(record.new_lessons.len(), 1);
        assert_eq!(record.new_lessons[0].text, "沙滩没有物资，去码头找");
        assert!(record.new_lessons[0].lesson_id.is_empty());
        assert_eq!(record.usage_updates.len(), 1);
    }

    #[test]
    fn consolidation_accepts_symbol_and_word_condition_operators() {
        for operator in ["==", "equal"] {
            let content = json!({
                "consolidation_record": {
                    "period_summary": "整理",
                    "new_lessons": [{
                        "lesson_id": "l1",
                        "text": "独自时先观察",
                        "applicable_when": [{
                            "kind": "situation",
                            "field": "people_here",
                            "operator": operator,
                            "value": "none"
                        }],
                        "not_applicable_when": [],
                        "confidence": 0.5,
                        "generation": 0
                    }],
                    "lesson_revisions": [],
                    "meta_lessons": [],
                    "usage_updates": []
                }
            })
            .to_string();
            let reply = ConsolidationV2Reply::parse(&content).unwrap();
            reply.validate().unwrap();
            assert_eq!(
                reply.consolidation_record.new_lessons[0]
                    .applicable_when
                    .len(),
                1
            );
        }
    }

    #[test]
    fn lenient_consolidation_keeps_valid_items_and_drops_bad_ones() {
        let content = json!({
            "consolidation_record": {
                "period_summary": "整理",
                "new_lessons": [
                    {"text": "有效经验", "confidence": 0.7},
                    {"text": "", "confidence": 0.9},
                    {"text": "缺把握度"}
                ],
                "lesson_revisions": [
                    {"lesson_id": "l1", "action": "weaken", "rationale": "削弱", "evidence": []},
                    {"lesson_id": "", "action": "retire"}
                ]
            }
        })
        .to_string();
        let reply = ConsolidationV2Reply::parse_lenient(&content).unwrap();
        let record = reply.consolidation_record;
        assert_eq!(record.new_lessons.len(), 2);
        assert_eq!(record.new_lessons[1].confidence, 0.5);
        assert_eq!(record.lesson_revisions.len(), 1);
    }
}
