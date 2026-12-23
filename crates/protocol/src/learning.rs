//! 二阶学习：教训的适用条件、使用效果、修正与生命周期。
//! 这里只定义线上可见的结构；教训本身属于角色私人认知，不进入公共事件流。

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonStatus {
    Candidate,
    Supported,
    Weakened,
    Rejected,
    Retired,
    Unstable,
}

impl LessonStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Candidate => "candidate",
            Self::Supported => "supported",
            Self::Weakened => "weakened",
            Self::Rejected => "rejected",
            Self::Retired => "retired",
            Self::Unstable => "unstable",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonOrigin {
    #[default]
    Direct,
    Meta,
}

impl LessonOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Meta => "meta",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonConditionKind {
    Situation,
    TargetState,
    SelfState,
    Environment,
    Relationship,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConditionOperator {
    #[serde(alias = "==")]
    Equal,
    #[serde(alias = "!=")]
    NotEqual,
    #[serde(alias = ">")]
    Greater,
    #[serde(alias = "<")]
    Less,
    In,
    NotIn,
}

impl ConditionOperator {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Equal => "==",
            Self::NotEqual => "!=",
            Self::Greater => ">",
            Self::Less => "<",
            Self::In => "in",
            Self::NotIn => "not_in",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LessonConditionView {
    pub kind: LessonConditionKind,
    pub field: String,
    pub operator: ConditionOperator,
    pub value: Value,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvidenceRefView {
    pub event_id: String,
    pub tick: f64,
    pub outcome_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LessonUsageStatsView {
    #[serde(default)]
    pub referenced: u32,
    #[serde(default)]
    pub helpful: u32,
    #[serde(default)]
    pub neutral: u32,
    #[serde(default)]
    pub harmful: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_referenced_at: Option<f64>,
    /// 最近一次评估这条教训效果的模型；供按模型区分学习信号。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evaluated_by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LessonView {
    pub lesson_id: String,
    pub text: String,
    #[serde(default)]
    pub applicable_when: Vec<LessonConditionView>,
    #[serde(default)]
    pub not_applicable_when: Vec<LessonConditionView>,
    pub confidence: f64,
    #[serde(default)]
    pub evidence_for: Vec<EvidenceRefView>,
    #[serde(default)]
    pub evidence_against: Vec<EvidenceRefView>,
    #[serde(default)]
    pub usage_stats: LessonUsageStatsView,
    pub status: LessonStatus,
    pub created_at: f64,
    pub updated_at: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_lesson_id: Option<String>,
    #[serde(default)]
    pub generation: u32,
    /// 直接经验还是关于「如何学习/修正教训」的元教训。
    #[serde(default)]
    pub origin: LessonOrigin,
    /// 无证据的修正先标为 speculative，不直接改变 confidence。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub speculative: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureAttributionKind {
    None,
    ActionChoice,
    LessonMisapplication,
    InformationGap,
    EnvironmentChange,
    ExecutionError,
    SurvivalNeglect,
}

impl FailureAttributionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::ActionChoice => "action_choice",
            Self::LessonMisapplication => "lesson_misapplication",
            Self::InformationGap => "information_gap",
            Self::EnvironmentChange => "environment_change",
            Self::ExecutionError => "execution_error",
            Self::SurvivalNeglect => "survival_neglect",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FailureAttributionView {
    pub kind: FailureAttributionKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lesson_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary_kind: Option<FailureAttributionKind>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub explanation: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurvivalThreatKind {
    Injury,
    Illness,
    Poison,
    Cold,
    Danger,
}

impl SurvivalThreatKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Injury => "injury",
            Self::Illness => "illness",
            Self::Poison => "poison",
            Self::Cold => "cold",
            Self::Danger => "danger",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Injury => "受伤",
            Self::Illness => "疾病",
            Self::Poison => "中毒",
            Self::Cold => "寒冷",
            Self::Danger => "危险",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurvivalThreatSeverity {
    Mild,
    Moderate,
    Severe,
}

impl SurvivalThreatSeverity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mild => "mild",
            Self::Moderate => "moderate",
            Self::Severe => "severe",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SurvivalThreatView {
    pub kind: SurvivalThreatKind,
    pub severity: SurvivalThreatSeverity,
    #[serde(default)]
    pub approximate: bool,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health_loss_per_hour: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eta_minutes: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub treatment: Vec<String>,
    #[serde(skip)]
    pub treatment_locales: Vec<String>,
    #[serde(skip)]
    pub treatment_props: Vec<String>,
    #[serde(skip)]
    pub treatment_verbs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SurvivalThreatsView {
    pub threats: Vec<SurvivalThreatView>,
    #[serde(default)]
    pub autopilot_active: bool,
    pub message: String,
}

impl SurvivalThreatsView {
    pub fn has_threat(&self, severity: SurvivalThreatSeverity) -> bool {
        self.threats
            .iter()
            .any(|threat| threat.severity == severity)
    }

    pub fn has_at_least(&self, severity: SurvivalThreatSeverity) -> bool {
        self.threats.iter().any(|threat| {
            matches!(
                (threat.severity, severity),
                (SurvivalThreatSeverity::Severe, _)
                    | (
                        SurvivalThreatSeverity::Moderate,
                        SurvivalThreatSeverity::Moderate | SurvivalThreatSeverity::Mild
                    )
                    | (SurvivalThreatSeverity::Mild, SurvivalThreatSeverity::Mild)
            )
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurvivalDecision {
    DeferSurvival,
    HandleSurvival,
    Uncertain,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SurvivalThreatSeenView {
    pub kind: SurvivalThreatKind,
    pub severity: SurvivalThreatSeverity,
    #[serde(default)]
    pub handled: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SurvivalThreatAssessmentView {
    #[serde(default)]
    pub threats_seen: Vec<SurvivalThreatSeenView>,
    pub overall_decision: SurvivalDecision,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub justification: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonEffect {
    Helpful,
    Neutral,
    Harmful,
    Unknown,
}

impl LessonEffect {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Helpful => "helpful",
            Self::Neutral => "neutral",
            Self::Harmful => "harmful",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LessonEffectivenessView {
    pub lesson_id: String,
    pub effect: LessonEffect,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MisapplicationReason {
    ConditionTooBroad,
    ConditionMissed,
    ContextMisread,
    LessonOutdated,
    LessonOvergeneralized,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MisapplicationSignalView {
    pub is_misapplication: bool,
    #[serde(default)]
    pub source: MisapplicationSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub misapplied_lesson_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why_misapplied: Option<MisapplicationReason>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MisapplicationSource {
    #[default]
    Explicit,
    FailureAttribution,
    HarmfulEffect,
    PreContradiction,
    LifecycleUnstable,
}

impl MisapplicationSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Explicit => "explicit",
            Self::FailureAttribution => "failure_attribution",
            Self::HarmfulEffect => "harmful_effect",
            Self::PreContradiction => "pre_contradiction",
            Self::LifecycleUnstable => "lifecycle_unstable",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonApplicabilityVerdict {
    Applicable,
    LowConfidenceApplicable,
    NotApplicable,
    Uncertain,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchedConditionView {
    pub condition_field: String,
    pub observed_value: String,
    /// applicable_when / not_applicable_when
    pub from: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LessonApplicabilityView {
    pub lesson_id: String,
    pub verdict: LessonApplicabilityVerdict,
    #[serde(default)]
    pub matched_conditions: Vec<MatchedConditionView>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    pub confidence: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonUsageKind {
    DirectGuidance,
    Constraint,
    RiskWarning,
    UseWithCaution,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LessonUsagePlanView {
    pub lesson_id: String,
    pub usage: LessonUsageKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub how: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonRevisionAction {
    Refine,
    Split,
    Merge,
    Weaken,
    Retire,
    NoChange,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LessonRevisionView {
    pub lesson_id: String,
    pub action: LessonRevisionAction,
    #[serde(default)]
    pub source: LessonRevisionSource,
    #[serde(default)]
    pub new_applicable_when: Vec<LessonConditionView>,
    #[serde(default)]
    pub new_not_applicable_when: Vec<LessonConditionView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_text: Option<String>,
    #[serde(default)]
    pub split_into: Vec<String>,
    #[serde(default)]
    pub merge_with: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_confidence: Option<f64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rationale: String,
    #[serde(default)]
    pub evidence: Vec<String>,
    /// 这条修正是生存情境下的误用信号，整理时降权处理。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub survival_context: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonRevisionSource {
    MetaLearning,
    #[default]
    Consolidation,
    Lifecycle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonRevisionStatus {
    Applied,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LessonSnapshotView {
    pub text: String,
    pub confidence: f64,
    pub status: LessonStatus,
    pub generation: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub parent_lesson_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LessonRevisionRecordView {
    pub sim_minutes: f64,
    pub clock: String,
    pub lesson_id: String,
    pub action: LessonRevisionAction,
    #[serde(default)]
    pub source: LessonRevisionSource,
    pub status: LessonRevisionStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<LessonSnapshotView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<LessonSnapshotView>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rationale: String,
    #[serde(default)]
    pub evidence: Vec<String>,
    /// 合并类修正实际并入的教训（规范化去重后）；其余动作为空
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub merge_with: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub survival_context: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonUsageSource {
    #[default]
    Pre,
    Post,
    Consolidation,
}

impl LessonUsageSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pre => "pre",
            Self::Post => "post",
            Self::Consolidation => "consolidation",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LessonUsageRecordView {
    pub lesson_id: String,
    #[serde(default)]
    pub source: LessonUsageSource,
    #[serde(default = "uncertain_verdict")]
    pub verdict: LessonApplicabilityVerdict,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<LessonUsageKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<LessonEffect>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub outcome_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default, alias = "at")]
    pub sim_minutes: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub clock: String,
}

fn uncertain_verdict() -> LessonApplicabilityVerdict {
    LessonApplicabilityVerdict::Uncertain
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetaLearningRecordView {
    pub sim_minutes: f64,
    pub clock: String,
    pub original_lesson_id: String,
    pub diagnosis: String,
    pub detail: String,
    #[serde(default)]
    pub evidence: Vec<String>,
    pub revision: LessonRevisionView,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta_lesson: Option<LessonView>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub perception_note: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub meta_unstable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LessonTransitionView {
    pub lesson_id: String,
    pub from_status: LessonStatus,
    pub to_status: LessonStatus,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    #[serde(default)]
    pub evidence: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LessonLifecycleRecordView {
    pub sim_minutes: f64,
    pub clock: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub period_summary: String,
    #[serde(default)]
    pub transitions: Vec<LessonTransitionView>,
    #[serde(default)]
    pub retired_lessons: Vec<String>,
    #[serde(default)]
    pub revived_lessons: Vec<String>,
    #[serde(default)]
    pub unstable_lessons: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StagnationReviewView {
    pub sim_minutes: f64,
    pub clock: String,
    pub rounds: u32,
    pub summary: String,
    #[serde(default)]
    pub questions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LessonUsageUpdateView {
    pub lesson_id: String,
    #[serde(default)]
    pub helpful: u32,
    #[serde(default)]
    pub neutral: u32,
    #[serde(default)]
    pub harmful: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_status: Option<LessonStatus>,
}

/// 智慧摘要：从行动回顾、教训库和校准记录现算的观察窗口，不新增存储、不参与世界行为。
/// 用来回答「这位居民有没有变更聪明」，也给世界锚定和校准提供前后对照。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WisdomSummaryView {
    /// 聚合用的行动回顾条数（有界窗口内）
    pub outcome_count: u32,
    /// 滚动预测准确度：预判已知的回顾里 accurate 的占比，0..1；unknown 不参与分母，
    /// 与目标推进率同口径；没有已知预判时为 0
    pub prediction_accuracy: f64,
    /// 预判准确度已知的回顾条数（非 unknown）；为 0 时准确度没有意义
    pub prediction_known_count: u32,
    /// 预测准确度趋势：窗口后一半减前一半，正数表示越来越准；回顾不足两条时为 0
    pub prediction_trend: f64,
    /// 目标进展已知的回顾条数（非 unknown）；为 0 时推进率没有意义
    pub goal_known_count: u32,
    /// 目标推进率：进展已知的回顾里 advanced 的占比
    pub goal_advance_rate: f64,
    /// 教训总数
    pub lesson_total: u32,
    /// 活跃教训数：未被拒绝或退役的
    pub lesson_active: u32,
    /// 活跃教训被评价过效果的次数（helpful + harmful）；为 0 时有用率没有意义
    pub lesson_evaluated: u32,
    /// 教训有用率：活跃教训模型口径的 helpful / (helpful + harmful)
    pub lesson_useful_rate: f64,
    /// 活跃教训被引用的总次数
    pub lesson_referenced: u32,
    /// 校准次数（有界窗口内）
    pub calibration_count: u32,
    /// 最近一次校准各维度 |delta| 之和，看人格漂移的强度
    pub calibration_recent_drift: f64,
}
