//! 观察仪的 Agent 投影与调用额度、用量、请求台账。只读，不作为村民观察输入。
use crate::{ActionResult, FactKind, InteractionStatus, VerbKind, WorldFact};
use serde::{Deserialize, Serialize};

/// 会话停止的原因类别。前三种让全镇暂停：停下的村民不再做决定，世界却照走的话，
/// 他会一路饿着渴着直到失能、死去，玩家多半还没发现。
/// 等模型不算出错，也不暂停全镇：模型一能用就自动接着走；谁都还不能思考时 host 让时间停着。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PauseKind {
    #[default]
    Fault,
    Budget,
    Stale,
    /// 还没有能用的模型：没选模型、选的服务已删，或远程服务还没填密钥
    NoModel,
}
impl PauseKind {
    pub fn holds_town(self) -> bool {
        matches!(self, Self::Fault | Self::Budget | Self::Stale)
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Fault => "故障暂停",
            Self::Budget => "额度用尽",
            Self::Stale => "回复过时",
            Self::NoModel => "等模型",
        }
    }
}

/// 故障暂停的原因类别，前端据此给出能直接去修的按钮。非模型原因和旧存档是 Other。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldCause {
    /// 密钥无效、过期或没有权限
    Auth,
    /// 连不上服务：网络不通、超时
    Network,
    /// 账户余额不足
    Balance,
    /// 服务里没有这个模型名
    Model,
    /// 服务拒收或暂时出错：限流、服务端错误等
    Rejected,
    /// 回复格式不对，解析不了
    Reply,
    /// 上下文缩减重试用尽
    Context,
    #[default]
    Other,
}

/// 村民此刻的状态；按严重程度从前往后判断，前端按值查文案。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    /// 已死亡：停止决策，需要明确的复活手段
    Dead,
    /// 故障暂停
    Fault,
    /// 额度用尽
    Budget,
    /// 回复接连过时（全镇随之暂停）
    Stale,
    /// 需要救助：失能，无法自主活动或决策
    Rescue,
    /// 交谈中
    Chatting,
    /// 互动中：等待双方活动结束
    Interacting,
    /// 整理记忆：正在等记忆整理的模型响应
    Reflecting,
    /// 思考中：正在等生活决策的模型响应
    Thinking,
    /// 行动中：等待世界返回动作结果
    Acting,
    /// 等待中：模型主动等待某个时刻或事件
    Waiting,
    /// 待决定：等世界继续后决定下一步
    Undecided,
    /// 玩家正在附身操作，AI 暂停决策
    Manual,
    /// 待设置：等待设置世界观
    Unconfigured,
    /// 等模型：还没有能用的模型，连上或选好后自动开始行动
    NoModel,
}
impl AgentState {
    pub fn paused(kind: PauseKind) -> Self {
        match kind {
            PauseKind::Fault => Self::Fault,
            PauseKind::Budget => Self::Budget,
            PauseKind::Stale => Self::Stale,
            PauseKind::NoModel => Self::NoModel,
        }
    }
}

/// 请求种类。存档里旧的中文值可反序列化。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RequestKind {
    #[default]
    #[serde(alias = "生活决策")]
    Life,
    #[serde(alias = "记忆整理")]
    Reflection,
    /// 轮到本人发言时的单次请求；只带交谈规则、摘要、目标和本轮对话。
    Chat,
    /// 生活动作提交前的自省；确认或修正草案，不直接改变世界。
    ActionReflection,
    /// 动作完成后的事后对照；只评估不重新决策。
    PostActionReview,
    /// 周期整理之后的人格与策略校准；只微调倾向参数。
    Calibration,
    /// 二阶学习：行动后归因与教训效果。
    PostActionReviewV2,
    /// 二阶学习：行动前教训适用性评估。
    PreActionReflectionV3,
    /// 二阶学习：教训被误用后的诊断与修正。
    MetaLearningReview,
    /// 二阶学习：结构化教训整理。
    ConsolidationV2,
    /// 二阶学习：教训生命周期审计。
    LessonLifecycle,
    /// 吃喝自动处理完成后只生成一句内心想法。
    AutopilotThought,
}

/// 请求结果。存档里旧的中文值可反序列化。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestStatus {
    #[serde(alias = "进行中")]
    InFlight,
    #[serde(alias = "采纳")]
    Adopted,
    #[serde(alias = "格式重发")]
    FormatRetry,
    #[serde(alias = "过时退回")]
    Outdated,
    #[serde(alias = "失败")]
    Failed,
    #[serde(alias = "重启丢弃")]
    Dropped,
    /// 外部受控动作接管，迟到回复不执行。
    #[serde(alias = "受控操作取消")]
    Controlled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalStatus {
    Active,
    Paused,
    Completed,
    Abandoned,
    Failed,
}
impl GoalStatus {
    pub fn is_open(self) -> bool {
        matches!(self, Self::Active | Self::Paused)
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Active => "进行中",
            Self::Paused => "已暂停",
            Self::Completed => "已完成",
            Self::Abandoned => "已放弃",
            Self::Failed => "失败",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryKind {
    Episode,
    Recognition,
    Experience,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryStatus {
    Active,
    Candidate,
    Superseded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceSource {
    Observed,
    Reported,
    Inferred,
    /// 周期整理提炼出的长期认知，来源仍是整理引用的动作回执事件。
    Consolidated,
}

/// 名册里每拍都带的 Agent 状态：画面和各面板判断用，名册每 0.1 秒整份广播，所以只放它们每拍要看的。
/// 目标、动作结果、互动和记着的事是角色卡细节（ResidentDetailView），不随名册发；调用次数和 token
/// 在消耗页（ResidentUsage）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResidentAgentView {
    pub state: AgentState,
    pub reason: String,
    /// 在等时等什么、最迟几点醒来；没在等就省略
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<AgentWaitView>,
    /// 最近定下或改过的进行中目标；换了，画面上这个人头上冒灯泡。没有进行中的目标时省略
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_goal: Option<GoalMark>,
    /// 最近一次自己发起、被对方婉拒的邀请的编号；换了，画面上这个人头上冒怒气。没有时省略
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declined_invitation: Option<String>,
}

/// 一个目标此刻的记号：编号和最近改动的时刻，画面只用它认「换了没有」。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoalMark {
    pub id: String,
    pub updated_at: f64,
}

/// 角色卡「目标与记忆」里的细节。一位村民的这一份有好几 KB，只发给说了在看他的连接
/// （ClientMsg::WatchResident → ServerMsg::ResidentDetail），说的时候一份，之后变了才发。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CharacterStateView {
    pub kind: String,
    pub label: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_minutes: Option<f64>,
    pub magnitude: f64,
    pub visibility: String,
    pub blocks_action: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutopilotThoughtView {
    pub sim_minutes: f64,
    pub clock: String,
    pub thought: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub action: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResidentDetailView {
    pub goals: Vec<ResidentGoalView>,
    pub results: Vec<ActionResultView>,
    pub interactions: Vec<ResidentInteractionView>,
    pub memories: Vec<ResidentMemoryView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<CharacterStateView>,
    /// 最近一次行动前自省；只给角色卡看，不进公共事件流。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reflection: Option<ActionReflectionView>,
    /// 成长回路的可见记录；都只进角色卡，不进公共事件流。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outcome_records: Vec<OutcomeRecordView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub consolidation_records: Vec<ConsolidationRecordView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calibration_records: Vec<CalibrationRecordView>,
    /// 智慧摘要：从成长记录现算的观察窗口，只给角色卡看，不参与世界行为。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wisdom: Option<crate::WisdomSummaryView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personality: Option<PersonalityView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_model: Option<SelfModelView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_goal_adjustment: Option<PendingGoalAdjustmentView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mental_models: Vec<MentalModelView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub social_offers: Vec<SocialOfferView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alliances: Vec<AllianceView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub promises: Vec<PromiseView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<EnvironmentDetailView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub perception: Option<PerceptionView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<crate::SkillView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<crate::OwnedToolView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resource_nodes: Vec<crate::ResourceNodeView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relationships: Vec<RelationshipView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emotions: Option<EmotionView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<ConflictView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub culture: Option<CultureView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wallet: Option<WalletView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bank: Option<BankAccountView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loans: Vec<LoanContractView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owned_props: Vec<OwnedPropView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub life: Option<LifeView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub employments: Vec<EmploymentContractView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leases: Vec<LeaseContractView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lessons: Vec<crate::LessonView>,
    /// 合并后旧教训 ID 到规范条目的映射；旧条目仍保留在 lessons 里供折叠展示。
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub lesson_merges: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_revisions: Vec<crate::LessonRevisionView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_meta_lessons: Vec<crate::LessonView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revision_history: Vec<crate::LessonRevisionRecordView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lesson_usage_records: Vec<crate::LessonUsageRecordView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meta_learning_records: Vec<crate::MetaLearningRecordView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lifecycle_records: Vec<crate::LessonLifecycleRecordView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stagnation_reviews: Vec<crate::StagnationReviewView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub autopilot_thoughts: Vec<AutopilotThoughtView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub survival_threats: Option<crate::SurvivalThreatsView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeaseContractView {
    pub id: String,
    pub owner: String,
    pub user: String,
    pub prop: String,
    pub fee: i64,
    pub until_day: i64,
    pub status: EmploymentStatus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmploymentContractView {
    pub id: String,
    pub employer: String,
    pub employee: String,
    pub wage: i64,
    pub until_day: i64,
    pub status: EmploymentStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmploymentStatus {
    Active,
    Ended,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LifeView {
    pub age_days: f64,
    pub stage: LifeStage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LifeStage {
    Child,
    Adult,
    Elder,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OwnedPropView {
    pub id: String,
    pub name: String,
    pub locale: String,
    pub quantity: u32,
    pub source: OwnedPropSource,
    pub tradable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnedPropSource {
    Claim,
    Gift,
    Inheritance,
    Purchase,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoanContractView {
    pub id: String,
    pub principal: i64,
    pub outstanding: i64,
    pub due_day: i64,
    pub status: LoanContractStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoanContractStatus {
    Active,
    Repaid,
    Defaulted,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BankAccountView {
    pub deposits: i64,
    pub debt: i64,
    pub credit_limit: i64,
    pub credit_score: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WalletView {
    pub currency: String,
    pub balance: i64,
    pub debt: i64,
    pub credit_limit: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CultureView {
    pub norms: Vec<CultureNormView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stories: Vec<CultureStoryView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CultureStoryView {
    pub text: String,
    pub at: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CultureNormView {
    pub name: String,
    pub weight: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConflictView {
    pub actor_id: String,
    pub name: String,
    pub severity: f64,
    pub cause: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmotionView {
    pub valence: f64,
    pub stress: f64,
    pub grief: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta: Option<EmotionDeltaView>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EmotionDeltaView {
    pub valence: f64,
    pub stress: f64,
    pub grief: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RelationshipView {
    pub actor_id: String,
    pub name: String,
    pub affinity: f64,
    pub trust: f64,
    pub fear: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta: Option<RelationshipDeltaView>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RelationshipDeltaView {
    pub at: f64,
    pub affinity: f64,
    pub trust: f64,
    pub fear: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PredictionAccuracy {
    Accurate,
    Optimistic,
    Pessimistic,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalProgress {
    Advanced,
    Stalled,
    Regressed,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutcomeRecordView {
    pub sim_minutes: f64,
    pub clock: String,
    pub summary: String,
    pub prediction_accuracy: PredictionAccuracy,
    pub goal_progress: GoalProgress,
    pub goal_note: String,
    pub unexpected_effects: Vec<String>,
    pub lesson: String,
    pub confidence_delta: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_attribution: Option<crate::FailureAttributionView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lesson_effectiveness: Vec<crate::LessonEffectivenessView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub misapplication_signal: Option<crate::MisapplicationSignalView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConsolidationRecordView {
    pub sim_minutes: f64,
    pub clock: String,
    pub period_summary: String,
    pub lessons: Vec<ConsolidatedLessonView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub new_lessons: Vec<crate::LessonView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lesson_revisions: Vec<crate::LessonRevisionView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meta_lessons: Vec<crate::LessonView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub usage_updates: Vec<crate::LessonUsageUpdateView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revision_history: Vec<crate::LessonRevisionRecordView>,
    pub relationship_updates: Vec<RelationshipUpdateView>,
    pub self_model: SelfModelView,
    pub goal_adjustment: Option<PendingGoalAdjustmentView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConsolidatedLessonView {
    pub text: String,
    pub evidence: String,
    pub confidence: f64,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RelationshipUpdateView {
    pub target: String,
    pub judgment: String,
    pub trust_delta: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalibrationAdjustmentView {
    pub dimension: String,
    pub delta: f64,
    pub reason: String,
    #[serde(default)]
    pub evidence: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalibrationRecordView {
    pub sim_minutes: f64,
    pub clock: String,
    pub summary: String,
    #[serde(default)]
    pub adjustments: Vec<CalibrationAdjustmentView>,
    pub personality_note: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PersonalityView {
    pub caution: f64,
    pub trust_baseline: f64,
    pub exploration: f64,
    pub social_initiative: f64,
    pub reflection_confidence: f64,
}
impl Default for PersonalityView {
    fn default() -> Self {
        Self {
            caution: 0.5,
            trust_baseline: 0.5,
            exploration: 0.5,
            social_initiative: 0.5,
            reflection_confidence: 0.5,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SelfModelView {
    pub strengths: Vec<String>,
    pub weaknesses: Vec<String>,
    pub identity_note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingGoalAdjustmentView {
    pub reason: String,
    pub suggested_long_term_goals: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReflectionGoalAlignment {
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReflectionRisk {
    None,
    Low,
    Medium,
    High,
}

/// 一次行动前自省的可见部分。内部想法已经进日记，这里保留自问、预测和最终理由。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionReflectionView {
    pub sim_minutes: f64,
    pub clock: String,
    pub internal_thought: String,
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
    pub correction_needed: bool,
    pub confidence: f64,
    pub reason: String,
    pub memory_note: String,
    /// 修正/确认引用的依据；人格倾向如何影响判断。
    #[serde(default)]
    pub evidence_used: Vec<String>,
    #[serde(default)]
    pub personality_influence: String,
    /// 反思建议先登记目标，以及建议的目标标题。
    #[serde(default)]
    pub should_register_goal: bool,
    #[serde(default)]
    pub suggested_goal: String,
    /// 这次行动预计消耗和不确定性；让下一轮反思看到自己当时怎么估的。
    #[serde(default)]
    pub expected_cost: String,
    #[serde(default)]
    pub uncertainty: f64,
    /// 失败后的替代路径，以及没有采用但值得保留的第二方案。
    #[serde(default)]
    pub counterfactual: String,
    #[serde(default)]
    pub second_best: String,
    #[serde(default)]
    pub target_presence_confidence: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub referenced_lessons: Vec<crate::LessonView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lesson_applicability: Vec<crate::LessonApplicabilityView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lesson_usage_plan: Vec<crate::LessonUsagePlanView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub survival_threat_assessment: Option<crate::SurvivalThreatAssessmentView>,
}

/// 村民在等什么：自己写的理由、最迟醒来的时刻，以及哪类事件来了会提前醒（只按时间等时没有）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentWaitView {
    pub reason: String,
    pub until: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<FactKind>,
}

/// 观察仪里的一条动作结果：动作结果本身加上动作种类。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionResultView {
    #[serde(flatten)]
    pub result: ActionResult,
    pub verb_kind: VerbKind,
}

/// 额度用尽、故障或回复接连过时导致的全镇暂停原因；由用户修改额度或检查服务后点开始继续。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldHold {
    pub resident_id: String,
    pub resident: String,
    pub kind: PauseKind,
    pub reason: String,
    /// 故障的原因类别；其他暂停是 Other
    #[serde(default)]
    pub cause: HoldCause,
    /// 这位村民用的模型服务（显示名）；host 按村民的模型绑定填，没有绑定时为空
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub provider: String,
}

/// 运行中可改的调用额度；并发和上下文窗口不在其中。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentLimits {
    pub calls_per_wake: u32,
    pub calls_per_day: u64,
    pub tokens_per_day: u64,
    pub total_calls: u64,
    pub total_tokens: u64,
    pub stale_replies_before_pause: u32,
    pub model_failures_before_pause: u32,
}

/// 一项额度的取值范围（闭区间）；max 为空表示没有上限。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LimitRange {
    pub min: u64,
    pub max: Option<u64>,
}

/// 设定中心可改的各项额度的取值范围，由 agent 的校验规则给出；前端按它检查输入。
/// 两项之间的约束（总 token 不小于每日 token）不在这里，由服务端校验后回报。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentLimitRanges {
    pub calls_per_wake: LimitRange,
    pub calls_per_day: LimitRange,
    pub tokens_per_day: LimitRange,
    pub total_calls: LimitRange,
    pub total_tokens: LimitRange,
    pub stale_replies_before_pause: LimitRange,
    pub model_failures_before_pause: LimitRange,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentUsage {
    pub lifetime_calls: u64,
    pub lifetime_tokens: u64,
    pub residents: Vec<ResidentUsage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResidentUsage {
    pub id: String,
    pub name: String,
    pub daily_calls: u64,
    pub daily_tokens: u64,
    #[serde(default)]
    pub daily_input_tokens: u64,
    #[serde(default)]
    pub daily_cache_hit_tokens: u64,
    pub replies: u64,
    pub stale_replies: u64,
    #[serde(default)]
    pub in_flight: bool,
    /// 停止原因（含类别文案）；没有停止时省略
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<String>,
}

/// 消耗页汇总：今天按各人当日账合计，累计按运行时总账；含在途预留。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UsageSummary {
    pub today_calls: u64,
    pub today_tokens: u64,
    pub today_input_tokens: u64,
    pub today_cache_hit_tokens: u64,
    pub lifetime_calls: u64,
    pub lifetime_tokens: u64,
    pub lifetime_input_tokens: u64,
    pub lifetime_cache_hit_tokens: u64,
    pub calls_per_day: u64,
    pub tokens_per_day: u64,
    pub total_calls: u64,
    pub total_tokens: u64,
    pub in_flight: u64,
    /// 交互池/成长池当前在途与排队数；旧数据或零值省略。
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub worker_interactive_active: u64,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub worker_interactive_queued: u64,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub worker_growth_active: u64,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub worker_growth_queued: u64,
}

fn is_zero_u64(value: &u64) -> bool {
    *value == 0
}

/// 一次模型请求的台账行。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestView {
    pub id: u64,
    pub resident_id: String,
    pub resident: String,
    pub kind: RequestKind,
    pub clock: String,
    pub sim_minutes: f64,
    pub sent_at: u64,
    pub reserved_tokens: u64,
    pub estimated_tokens: u64,
    pub status: RequestStatus,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_hit_tokens: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResidentInteractionView {
    pub id: String,
    pub title: String,
    pub status: InteractionStatus,
    pub participants: Vec<String>,
    pub result: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanStepStatusView {
    Pending,
    Active,
    Done,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanStepView {
    pub id: String,
    pub title: String,
    pub status: PlanStepStatusView,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depends_on: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verb: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<f64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fallback: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResidentGoalView {
    pub id: String,
    pub title: String,
    pub status: GoalStatus,
    pub reason: String,
    pub commitment: String,
    pub next_steps: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plan_steps: Vec<PlanStepView>,
    pub updated_at: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MentalModelView {
    pub target: String,
    pub name: String,
    pub goal_guess: String,
    pub goal_confidence: f64,
    #[serde(default)]
    pub knowledge_guess: Vec<String>,
    pub trust: f64,
    pub hostility: f64,
    pub deception_risk: f64,
    #[serde(default)]
    pub evidence: Vec<String>,
    pub updated_at: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SocialOfferView {
    pub id: String,
    pub from: String,
    pub from_name: String,
    pub kind: String,
    pub terms: String,
    pub expires_minutes: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SocialMemberView {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AllianceView {
    pub id: String,
    pub members: Vec<SocialMemberView>,
    pub terms: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromiseView {
    pub id: String,
    pub from: String,
    pub from_name: String,
    pub to: String,
    pub to_name: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_clock: Option<String>,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentTrapView {
    pub id: String,
    pub locale: String,
    pub kind: String,
    pub owner: String,
    pub owner_name: String,
    pub expires_minutes: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentFireView {
    pub locale: String,
    pub owner: String,
    pub owner_name: String,
    pub intensity: f64,
    pub expires_minutes: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentBarricadeView {
    pub locale: String,
    pub owner: String,
    pub owner_name: String,
    pub expires_minutes: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentBrokenPropView {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentMarkView {
    pub locale: String,
    pub owner: String,
    pub owner_name: String,
    pub symbol: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentDetailView {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub traps: Vec<EnvironmentTrapView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fires: Vec<EnvironmentFireView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub barricades: Vec<EnvironmentBarricadeView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub broken_props: Vec<EnvironmentBrokenPropView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<EnvironmentMarkView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PerceptionView {
    pub light: String,
    pub exposure: crate::Exposure,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResidentMemoryView {
    pub memory_id: u64,
    pub kind: MemoryKind,
    pub source: EvidenceSource,
    pub status: MemoryStatus,
    pub confidence: f64,
    pub text: String,
    pub at: f64,
    pub replaces: Vec<u64>,
    pub events: Vec<WorldFact>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub importance: f64,
}
