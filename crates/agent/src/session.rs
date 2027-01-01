//! 可存档的村民会话。会话、目标和一次唤醒分别计数、分别结束。
//! 字段按职责分组；分组用 `#[serde(flatten)]` 平铺，存档 JSON 与分组前相同。
use crate::{
    budget::Account,
    conversation::{Message, ModelReply, ToolCall},
};
pub use protocol::{GoalStatus, HoldCause, PauseKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// 提示词保留所有当前事务和最近这么多个已结束目标。
pub const CLOSED_GOALS_IN_CONTEXT: usize = 4;

fn action_reflection_default() -> bool {
    false
}

/// 角色卡有界窗口的上限；超出后丢弃最旧的，避免 world.json 重新长大。
const OUTCOME_RECORDS_MAX: usize = 20;
const CONSOLIDATION_RECORDS_MAX: usize = 5;
const CALIBRATION_RECORDS_MAX: usize = 5;
const MEMORY_CANDIDATES_MAX: usize = 16;
/// 一阶心智模型的数量上限；只留最近接触过的人，避免世界存档跟着人数无限增长。
const MENTAL_MODELS_MAX: usize = 24;
/// 只保留最近几条已学到但尚未在行为中体现的教训。
const PENDING_LESSONS_MAX: usize = 3;
const META_RECORDS_MAX: usize = 10;
const LIFECYCLE_RECORDS_MAX: usize = 5;
const AUTOPILOT_THOUGHTS_MAX: usize = 20;
const REVISION_HISTORY_MAX: usize = 32;
const LESSON_USAGE_RECORDS_MAX: usize = 64;
const PENDING_META_TRIGGERS_MAX: usize = 8;
/// 结构化教训库的总上限；超出后按价值淘汰，避免 world.json 随长期游玩长大。
const LESSONS_MAX: usize = 48;
/// 校准连续失败超过这个次数就放弃本次校准，等下一轮整理再触发。
pub(crate) const CALIBRATION_RETRIES_MAX: u32 = 2;
/// 教训超过这个模拟分钟数没被引用也没被更新，就开始按整理周期衰减置信度。
const LESSON_DECAY_AFTER_MINUTES: f64 = 4320.0;
/// 每次整理对闲置教训衰减的置信度；衰减是渐进的，靠多个周期慢慢淡忘。
const LESSON_DECAY_STEP: f64 = 0.04;
/// 衰减不会把置信度压到这条线以下，给教训留一条靠新证据恢复的路。
const LESSON_DECAY_FLOOR: f64 = 0.05;
/// 世界锚定否决一次 helpful 自评时的置信度惩罚：动作客观没成功，模型却说教训有用。
const LESSON_WORLD_ANCHOR_PENALTY: f64 = 0.05;
/// 最近被引用过的教训在这个窗口内免于淘汰，避免把正在用的教训剪掉。
const LESSON_PRUNE_PROTECT_MINUTES: f64 = 4320.0;

/// 事后评估留下的候选长期记忆：只有整理提炼后才会进入 MemoryStore。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryCandidate {
    pub at: f64,
    pub text: String,
    pub importance: f64,
    pub tags: Vec<String>,
}

/// 从 Post 或校准学到、但还没在行为里体现的教训。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingLesson {
    pub text: String,
    pub source_outcome_id: String,
    pub created_at: f64,
    #[serde(default)]
    pub applied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_at: Option<f64>,
    #[serde(default = "one_u32")]
    pub repeated: u32,
    #[serde(default)]
    pub survival_context: bool,
    #[serde(default = "one_f64")]
    pub importance: f64,
}

fn one_u32() -> u32 {
    1
}

fn one_f64() -> f64 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingMetaLearning {
    pub lesson_id: String,
    pub signal: protocol::MisapplicationSignalView,
    pub outcome_id: String,
    pub created_at: f64,
}

/// 本人最后一次亲眼看见某人时，他在哪。只有看见才更新，不从旧记忆推断当前位置。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AutopilotState {
    #[serde(default)]
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_locale: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_prop: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_verb: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_need: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<f64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_notice_cursor: Option<u64>,
    /// 自动处理被外部打断后，先让模型自己决定一段时间。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_until: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LastSeen {
    pub name: String,
    pub locale: String,
    pub at: f64,
}

/// 本人对另一个人的主观判断。它是猜测，不是世界事实；来源和置信度与内容一起保存。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct MentalModel {
    pub target: String,
    #[serde(default)]
    pub goal_guess: String,
    #[serde(default)]
    pub goal_confidence: f64,
    #[serde(default)]
    pub knowledge_guess: Vec<String>,
    /// 对对方信任自己的估计，-1 到 1。
    #[serde(default)]
    pub trust: f64,
    /// 对对方敌意的估计，0 到 1。
    #[serde(default)]
    pub hostility: f64,
    /// 对对方正在欺骗或隐瞒的估计，0 到 1。
    #[serde(default)]
    pub deception_risk: f64,
    #[serde(default)]
    pub evidence: Vec<String>,
    pub updated_at: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum GoalCondition {
    Action { verb: String, locale: String },
    Interaction { interaction_id: String },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanStepStatus {
    #[default]
    Pending,
    Active,
    Done,
    Failed,
    Skipped,
}

impl PlanStepStatus {
    pub fn is_open(self) -> bool {
        matches!(self, Self::Pending | Self::Active)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanStep {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub status: PlanStepStatus,
    /// 依赖同一目标里更早的步骤；前置失败时本步跳过。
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Goal {
    pub id: String,
    pub title: String,
    pub condition: GoalCondition,
    pub status: GoalStatus,
    pub next_steps: Vec<String>,
    /// 结构化的多步计划；旧目标没有这一项时为空，`next_steps` 继续可用。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plan_steps: Vec<PlanStep>,
    pub commitment: String,
    pub reason: String,
    pub created_at: f64,
    pub updated_at: f64,
    /// 模型填写的约定时刻，如 `D2 14:00`；只供规划参考，不拦截提前行动。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_clock: Option<String>,
    pub evidence: Vec<u64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto_filled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestStamp {
    pub id: u64,
    pub epoch: u64,
    pub revision: u64,
    pub seen_cursor: u64,
    pub sim_minutes: f64,
    pub reserved_tokens: u64,
    pub day: i64,
    /// 发出的正文字节数，回复带 usage 时用来校准系数。
    #[serde(default)]
    pub sent_bytes: u64,
    /// 发出时 system、工具与摘要的哈希；前缀变化后精确计数作废。
    #[serde(default)]
    pub prefix_digest: u64,
    /// 请求种类；回复按种类进不同的对话。
    #[serde(default)]
    pub kind: protocol::RequestKind,
}

/// 上一次请求精确计过数的前缀：system、工具、摘要与前 `messages` 条会话消息。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KnownPrefix {
    pub prefix_digest: u64,
    pub messages: usize,
    pub tokens: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PendingTool {
    Interaction {
        call: ToolCall,
        interaction_id: String,
    },
    Actions {
        call: ToolCall,
        group_id: String,
        /// 邀请到达时已返回“仍在执行”的工具结果；继续跟踪实际动作，最终结果另作通知。
        #[serde(default)]
        reported_running: bool,
    },
    Wait {
        call: ToolCall,
        until: f64,
        after_cursor: u64,
        event: Option<protocol::FactKind>,
        /// 发出交谈邀请后的等待：结束时把这个邀请的状态一并返回。
        #[serde(default)]
        invitation: Option<String>,
        /// 空闲门控：代码代替模型放的等待。结束时不给会话写回执，
        /// 有新事件或轮到发言就交回主循环发真请求，什么都没发生就继续空闲。
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        gated: bool,
    },
}
impl PendingTool {
    pub fn blocks_request(&self) -> bool {
        !matches!(
            self,
            Self::Actions {
                reported_running: true,
                ..
            }
        )
    }
    pub fn call(&self) -> &ToolCall {
        match self {
            Self::Actions { call, .. }
            | Self::Wait { call, .. }
            | Self::Interaction { call, .. } => call,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sleep {
    pub until: f64,
    pub reason: String,
    pub wake_on_notice: bool,
    pub after_cursor: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FailureStreak {
    pub key: String,
    pub count: u32,
}

/// 停止状态：原因文本与类别，只由 `Session::pause` 与 `Session::resume` 成对修改。
/// 没有停止时 reason 为空。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Pause {
    #[serde(default, rename = "paused")]
    reason: Option<String>,
    /// 与 reason 配套；旧存档没有这个字段时按故障处理。
    #[serde(default, rename = "pause_kind")]
    kind: PauseKind,
    /// 故障的原因类别，供前端给出修复按钮；旧存档和其他原因是 Other，不写出。
    #[serde(
        default,
        rename = "pause_cause",
        skip_serializing_if = "is_other_cause"
    )]
    cause: HoldCause,
}
fn is_other_cause(cause: &HoldCause) -> bool {
    *cause == HoldCause::Other
}

/// 生活决策回复的累计数与其中过时退回数，供评估过时比例。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Tally {
    #[serde(default)]
    pub replies: u64,
    #[serde(default)]
    pub stale_replies: u64,
}

/// 事件游标：模型已确认看过的事件、已随请求送出的事件、最近处理过的通知。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Cursors {
    #[serde(rename = "acknowledged_cursor")]
    pub acknowledged: u64,
    #[serde(rename = "delivered_cursor")]
    pub delivered: u64,
    #[serde(rename = "last_notice_cursor")]
    pub last_notice: u64,
    /// 已折叠进摘要的最后一个事件；之后的事件还在会话原文里，不必再当记忆附带。
    #[serde(default, rename = "folded_through_cursor")]
    pub folded_through: u64,
    /// 最近看过的「有人来了」事件；目标里的人来了会提前结束停留（runtime/arrivals.rs）。
    #[serde(default, rename = "last_presence_cursor")]
    pub last_presence: u64,
}

/// 一次唤醒的等待与计数，只经 Session 的方法修改。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Wake {
    #[serde(default)]
    sleep: Option<Sleep>,
    #[serde(default)]
    wake_calls: u32,
    /// 上次因轮到发言而唤醒时的动作版本；同一版本只唤醒一次。
    #[serde(default)]
    last_chat_revision: Option<u64>,
}

/// 连续计数：相同问题、过时回复、模型失败。成功一次即清零。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Streaks {
    #[serde(default)]
    pub failures: FailureStreak,
    /// 连续因世界变化过时被退回的回复数；采纳一次即清零。
    #[serde(default)]
    pub stale_streak: u32,
    /// 连续模型请求失败数；成功一次即清零。
    #[serde(default)]
    pub model_failures: u32,
    /// 连续动作提交失败次数；成功提交或重新醒来清零。只在内存里。
    #[serde(skip)]
    pub action_failures: u32,
    /// 最近一次观察的处境摘要；换地点、换道具、新事件或新提示时重置失败计数。
    #[serde(skip)]
    pub situation: Option<u64>,
    /// 生活轮次模型请求失败后，最早再发请求的现实时刻（unix 秒）。只在内存里：重启后直接重试。
    #[serde(skip)]
    pub retry_at: u64,
    /// 上一轮只有想法、没有动作时，下一轮带给模型的提醒；发出请求后清掉。
    #[serde(skip)]
    pub nudge: Option<String>,
    /// 本次醒来连续没有工具调用的生活轮次数；有动作或重新醒来就清零。
    #[serde(skip)]
    pub no_action: u32,
    /// 上一条因漏交玩法选择而要求重试的回合说明；同一回合只重试一次。只在内存里。
    #[serde(skip)]
    pub mode_duty_retry: Option<String>,
    /// 原地查看硬门控是否已经要求过一次重试；只有真实行动才清掉。只在内存里。
    #[serde(skip)]
    pub lookup_guard_retry: bool,
    /// 本次醒来行动前自省触发的重评重试次数；防止同一唤醒反复重试放大调用量。
    #[serde(skip)]
    pub reflection_retries: u32,
}

/// 折叠后的历史与精确计数的前缀。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Folded {
    #[serde(default)]
    pub compacted: String,
    #[serde(default)]
    pub compactions: u64,
    /// 只经 Session 的方法修改：前缀一变或上限改了就作废。
    #[serde(default)]
    known_tokens: Option<KnownPrefix>,
    /// 折叠归档的旧会话原文，按折叠编号。存档时由 host 拆成文件，不内嵌在运行时状态里。
    #[serde(default, deserialize_with = "deserialize_archives")]
    pub archives: BTreeMap<u64, Vec<Message>>,
}

// flatten 的中间表示不转换 JSON 对象的数字键；旧内嵌归档和直接状态恢复都要支持。
fn deserialize_archives<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<BTreeMap<u64, Vec<Message>>, D::Error> {
    BTreeMap::<String, Vec<Message>>::deserialize(de)?
        .into_iter()
        .map(|(key, value)| {
            key.parse()
                .map(|id| (id, value))
                .map_err(serde::de::Error::custom)
        })
        .collect()
}

/// 本段会话里已随请求发出的内容，下一轮不再重复；折叠后清空。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Shown {
    /// 已发出的目标集合哈希；集合或状态变化后下一轮再带目标。
    #[serde(default)]
    pub sent_goals_digest: u64,
    /// 已发出记忆索引对应的笔记版本；None 表示本段会话尚未发过。
    #[serde(default)]
    pub sent_notebook_revision: Option<u64>,
    /// 已展示过的自动记忆与主题页（path@revision）。
    #[serde(default)]
    pub shown_memory_ids: BTreeSet<u64>,
    #[serde(default)]
    pub shown_notes: BTreeSet<String>,
    /// 观察里慢变字段上次发出时的摘要值；相同就省略这个字段。
    #[serde(default)]
    pub observation_digests: BTreeMap<String, u64>,
}

/// 本场交谈发给模型的对话。第一轮带全量状态，之后只在末尾追加新台词和有变化的状态，
/// 每轮请求都以上一轮为前缀，能命中缓存；本人说过的话留在自己的调用里。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatTranscript {
    /// 这份记录属于哪场聊天；换了聊天或记录太长就重新开始。
    pub chat_id: String,
    /// 回复已被采纳的消息：user、assistant、tool 依次排列。
    pub messages: Vec<Message>,
    /// 已送达的状态：最后一句台词、最后一条通知与各状态字段的摘要值。
    pub seen: ChatSeen,
    /// 这一次轮到本人发言后已采纳的回复数；交出发言权后清零。
    pub attempts: u32,
    /// 在途请求新加的内容；回复被采纳才并入记录，过时或失败就丢弃，下一轮重新比较。
    pub pending: Option<ChatDelta>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChatSeen {
    pub seq: u64,
    pub notice: u64,
    pub digests: BTreeMap<String, u64>,
}

/// 一次交谈请求在记录末尾新加的内容。`restart` 为真时它是新记录的第一条。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatDelta {
    pub chat_id: String,
    pub restart: bool,
    pub message: Option<Message>,
    pub seen: ChatSeen,
}

impl ChatTranscript {
    /// 回复被采纳：在途内容并入记录。
    pub(crate) fn commit(&mut self) {
        let Some(delta) = self.pending.take() else {
            return;
        };
        if delta.restart {
            self.messages.clear();
            self.chat_id = delta.chat_id;
        }
        self.messages.extend(delta.message);
        self.seen = delta.seen;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InvitationReplyFailure {
    pub invitation_ids: Vec<String>,
    pub attempts: u32,
}
impl InvitationReplyFailure {
    /// 连续格式错误已达到搁置次数：本人暂缓一阵再回应。
    pub fn postponed(&self) -> bool {
        self.attempts >= crate::runtime::SAME_FAILURE_BEFORE_POSTPONE
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    #[serde(default)]
    pub invitation_reply_failure: Option<InvitationReplyFailure>,
    #[serde(default)]
    pub input: crate::context::input::InputState,
    pub id: u64,
    pub actor_id: String,
    /// 角色人设；世界行为规则单独存放在 `worldview`，不再拼进这里。
    pub instructions: String,
    /// 玩家设定的世界行为规则文本；所有人共享，旧会话为空时按世界设定回填。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub worldview: String,
    /// 结构化世界行为倾向；决定冲突、辱骂、财产、权谋、亲密等动作的权重与门控。
    #[serde(default, skip_serializing_if = "protocol::WorldBehavior::is_default")]
    pub world_behavior: protocol::WorldBehavior,
    /// 世界观身份锚点；旧会话没有就按空锚点读入。
    #[serde(default)]
    pub worldview_anchors: crate::worldview::IdentityAnchors,
    pub goals: BTreeMap<String, Goal>,
    pub messages: Vec<Message>,
    /// 本场交谈的对话记录，不进生活会话；交谈结束后清空。
    #[serde(default)]
    pub chat: ChatTranscript,
    pub pending: Vec<PendingTool>,
    pub in_flight: Option<RequestStamp>,
    #[serde(default)]
    pub last_request_id: u64,
    /// 产出最近一条回复的模型名；供学习信号按模型区分可信度，旧存档为空。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_model: Option<String>,
    #[serde(flatten)]
    pause: Pause,
    #[serde(flatten)]
    pub tally: Tally,
    #[serde(flatten)]
    pub cursors: Cursors,
    pub daily: Account,
    pub memory: crate::memory::MemoryStore,
    #[serde(default)]
    pub notebook: crate::notebook::Notebook,
    /// 最近一次行动前自省；只给角色卡和下一次自省看，不进公共事件流。
    #[serde(default)]
    pub last_action_reflection: Option<protocol::ActionReflectionView>,
    /// 当前模型能否做行动前自省；所有实际模型都走同一条成长链。
    #[serde(default = "action_reflection_default")]
    pub action_reflection: bool,
    /// 成长回路的人格倾向；由 Calibration 微调。
    #[serde(default)]
    pub personality: protocol::PersonalityView,
    /// 成长回路的自我认知。
    #[serde(default)]
    pub self_model: protocol::SelfModelView,
    /// 事后评估与周期提炼的角色卡记录（有界窗口，更早的只留摘要）。
    #[serde(default)]
    pub outcome_records: Vec<protocol::OutcomeRecordView>,
    #[serde(default)]
    pub consolidation_records: Vec<protocol::ConsolidationRecordView>,
    #[serde(default)]
    pub calibration_records: Vec<protocol::CalibrationRecordView>,
    /// 最近一次校准后经过的生活请求轮数；校准结算时清零。
    #[serde(default)]
    pub calibration_rounds: u32,
    /// 本轮校准连续失败的次数；成功或放弃时清零。
    #[serde(default)]
    pub calibration_failures: u32,
    #[serde(default)]
    pub pending_goal_adjustment: Option<protocol::PendingGoalAdjustmentView>,
    /// 整理确认后待写回世界的关系判断；下一次 poll 由运行器落到关系数值。
    #[serde(default)]
    pub pending_relationship_updates: Vec<protocol::RelationshipUpdateView>,
    /// 事后评估留下的候选长期记忆，供下一次整理提炼消费。
    #[serde(default)]
    pub memory_candidates: Vec<MemoryCandidate>,
    /// 近期已学到但尚未执行的教训；有界，关闭功能时为空。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_lessons: Vec<PendingLesson>,
    /// 最近几次 Pre 对结构化教训的使用反馈；供加速升级和后续审计消费。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lesson_usage_feedback: Vec<protocol::LessonUsageRecordView>,
    /// 最近一次生活草案发出时注入主循环的教训 ID；供事后评估判定注入是否真的被用到。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub injected_lesson_ids: Vec<String>,
    #[serde(default)]
    pub autopilot: AutopilotState,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub autopilot_thoughts: Vec<protocol::AutopilotThoughtView>,
    /// 连续由运行器判定为 survival_neglect 的次数，只用于审计。
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub survival_neglect_streak: u32,
    /// 空闲事件门控连续推迟的次数；发出一次真请求就清零。
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub idle_gates: u32,
    /// 上次教训生命周期审计时的「值得审计」摘要；相同说明没有新东西可审计。
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub lifecycle_last_signature: u64,
    /// 本人最后一次看见某人的位置；有界，旧存档为空。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub last_seen: BTreeMap<String, LastSeen>,
    /// 结构化教训库；每人的教训只属于本人，不共享 lesson_id。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lessons: BTreeMap<String, protocol::LessonView>,
    /// 结构化教训的作用域：创建时开着的玩法；无记录表示通用经验（旧存档同此）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lesson_modes: BTreeMap<String, String>,
    /// 适用却没被引用的教训次数（弱负反馈）；供校准与整理参考，有界。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lesson_unapplied: BTreeMap<String, u32>,
    /// 合并后旧教训 ID 到唯一规范条目的映射；旧条目停止计数，只保留来源关系。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lesson_merges: BTreeMap<String, String>,
    /// 二阶学习产出，等待 Consolidation 审核。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_revisions: Vec<protocol::LessonRevisionView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_meta_lessons: Vec<protocol::LessonView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_meta_learning: Vec<PendingMetaLearning>,
    #[serde(default)]
    pub meta_learning_period_count: u32,
    #[serde(default)]
    pub meta_quota_noted: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revision_history: Vec<protocol::LessonRevisionRecordView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_order_deferred_at: Option<f64>,
    /// 上次生命周期审计的世界时刻与整理周期计数。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_lifecycle_run_at: Option<f64>,
    #[serde(default)]
    pub lifecycle_periods: u32,
    #[serde(default)]
    pub lifecycle_failures: u32,
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub lifecycle_retry_at: f64,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub meta_unstable_flags: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meta_learning_records: Vec<protocol::MetaLearningRecordView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lifecycle_records: Vec<protocol::LessonLifecycleRecordView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stagnation_reviews: Vec<protocol::StagnationReviewView>,
    /// 对别人的目标、知识、信任和欺骗风险的一阶判断；不是世界事实。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mental_models: BTreeMap<String, MentalModel>,
    /// 行动失败后下一次生活请求要明确重规划的原因；发出一次后清掉。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replan_note: Option<String>,
    /// 上一次生活请求时的天气；天气变化时在下一轮注入 environment_change 提醒计划复评。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_weather: Option<protocol::WeatherKind>,
    /// 刚完成一次带成长字段的整理，需要紧接着做人格校准。
    #[serde(default)]
    pub needs_calibration: bool,
    #[serde(default)]
    pub needs_consolidation_v2: bool,
    #[serde(default)]
    pub consolidation_retries: u32,
    /// 一次整理周期只给一次修复机会。随存档保存：周期中途重启不再多给一次，
    /// 整理成功落地时清零（与 consolidation_retries 同进退）。
    #[serde(default)]
    pub consolidation_repair_done: bool,
    #[serde(default)]
    pub behavior: crate::behavior::BehaviorGuard,
    #[serde(flatten)]
    wake: Wake,
    #[serde(flatten)]
    pub streaks: Streaks,
    #[serde(flatten)]
    pub folded: Folded,
    #[serde(flatten)]
    pub shown: Shown,
    /// 上一轮生活决策里当场被退回的工具：参数格式错误，或查看、记目标这类工具的任何退回。
    /// 只在内存里，重启后从空开始。
    #[serde(skip)]
    retry_tools: BTreeSet<String>,
}

impl Session {
    pub fn new(id: u64, actor_id: &str, instructions: &str) -> Self {
        Self {
            invitation_reply_failure: None,
            input: Default::default(),
            id,
            actor_id: actor_id.into(),
            instructions: instructions.into(),
            worldview: String::new(),
            world_behavior: Default::default(),
            worldview_anchors: Default::default(),
            goals: BTreeMap::new(),
            messages: vec![],
            chat: ChatTranscript::default(),
            pending: vec![],
            in_flight: None,
            last_request_id: 0,
            last_model: None,
            pause: Pause::default(),
            tally: Tally::default(),
            cursors: Cursors::default(),
            daily: Account::default(),
            memory: Default::default(),
            notebook: Default::default(),
            last_action_reflection: None,
            action_reflection: action_reflection_default(),
            personality: Default::default(),
            self_model: Default::default(),
            outcome_records: Vec::new(),
            consolidation_records: Vec::new(),
            calibration_records: Vec::new(),
            calibration_rounds: 0,
            calibration_failures: 0,
            pending_goal_adjustment: None,
            pending_relationship_updates: Vec::new(),
            memory_candidates: Vec::new(),
            pending_lessons: Vec::new(),
            lesson_usage_feedback: Vec::new(),
            injected_lesson_ids: Vec::new(),
            autopilot: AutopilotState::default(),
            autopilot_thoughts: Vec::new(),
            survival_neglect_streak: 0,
            idle_gates: 0,
            lifecycle_last_signature: 0,
            last_seen: BTreeMap::new(),
            lessons: BTreeMap::new(),
            lesson_modes: BTreeMap::new(),
            lesson_unapplied: BTreeMap::new(),
            lesson_merges: BTreeMap::new(),
            pending_revisions: Vec::new(),
            pending_meta_lessons: Vec::new(),
            pending_meta_learning: Vec::new(),
            meta_learning_period_count: 0,
            meta_quota_noted: false,
            revision_history: Vec::new(),
            second_order_deferred_at: None,
            last_lifecycle_run_at: None,
            lifecycle_periods: 0,
            lifecycle_failures: 0,
            lifecycle_retry_at: 0.0,
            meta_unstable_flags: BTreeSet::new(),
            meta_learning_records: Vec::new(),
            lifecycle_records: Vec::new(),
            stagnation_reviews: Vec::new(),
            mental_models: BTreeMap::new(),
            replan_note: None,
            last_weather: None,
            needs_calibration: false,
            needs_consolidation_v2: false,
            consolidation_retries: 0,
            consolidation_repair_done: false,
            behavior: Default::default(),
            wake: Default::default(),
            streaks: Default::default(),
            folded: Default::default(),
            shown: Default::default(),
            retry_tools: Default::default(),
        }
    }
    /// 存进 world.json 的样子：记忆记录、笔记页和旧版本、折叠归档、上下文来源由 host 另存
    /// （记忆目录和流水），这里不带，也就不用为了存盘把它们整份克隆一遍。
    /// 每个字段都写出来：以后给会话加字段，编译器会要求在这里决定它跟不跟着 world.json 走。
    pub fn without_files(&self) -> Self {
        Self {
            invitation_reply_failure: self.invitation_reply_failure.clone(),
            input: crate::context::input::InputState {
                ceiling: self.input.ceiling,
                rejections: self.input.rejections,
                next_source: self.input.next_source,
                summary_source: self.input.summary_source,
                sources: BTreeMap::new(),
            },
            id: self.id,
            actor_id: self.actor_id.clone(),
            instructions: self.instructions.clone(),
            worldview: self.worldview.clone(),
            world_behavior: self.world_behavior,
            worldview_anchors: self.worldview_anchors.clone(),
            goals: self.goals.clone(),
            messages: self.messages.clone(),
            chat: self.chat.clone(),
            pending: self.pending.clone(),
            in_flight: self.in_flight.clone(),
            last_request_id: self.last_request_id,
            last_model: self.last_model.clone(),
            pause: self.pause.clone(),
            tally: self.tally.clone(),
            cursors: self.cursors.clone(),
            daily: self.daily.clone(),
            memory: crate::memory::MemoryStore {
                records: Vec::new(),
                ingested_cursor: self.memory.ingested_cursor,
                consolidated_cursor: self.memory.consolidated_cursor,
                revision: self.memory.revision,
            },
            notebook: crate::notebook::Notebook {
                through_event: self.notebook.through_event,
                last_reflection_at: self.notebook.last_reflection_at,
                retry_after: self.notebook.retry_after,
                failures: self.notebook.failures,
                revision: self.notebook.revision,
                pages: BTreeMap::new(),
                history: Vec::new(),
                legacy_archives: BTreeMap::new(),
                request: self.notebook.request.clone(),
                reading_dialogue: self.notebook.reading_dialogue.clone(),
            },
            last_action_reflection: self.last_action_reflection.clone(),
            action_reflection: self.action_reflection,
            personality: self.personality,
            self_model: self.self_model.clone(),
            outcome_records: self.outcome_records.clone(),
            consolidation_records: self.consolidation_records.clone(),
            calibration_records: self.calibration_records.clone(),
            calibration_rounds: self.calibration_rounds,
            calibration_failures: self.calibration_failures,
            pending_goal_adjustment: self.pending_goal_adjustment.clone(),
            pending_relationship_updates: self.pending_relationship_updates.clone(),
            memory_candidates: self.memory_candidates.clone(),
            pending_lessons: self.pending_lessons.clone(),
            lesson_usage_feedback: self.lesson_usage_feedback.clone(),
            injected_lesson_ids: self.injected_lesson_ids.clone(),
            autopilot: self.autopilot.clone(),
            autopilot_thoughts: self.autopilot_thoughts.clone(),
            survival_neglect_streak: self.survival_neglect_streak,
            idle_gates: self.idle_gates,
            lifecycle_last_signature: self.lifecycle_last_signature,
            last_seen: self.last_seen.clone(),
            lessons: self.lessons.clone(),
            lesson_modes: self.lesson_modes.clone(),
            lesson_unapplied: self.lesson_unapplied.clone(),
            lesson_merges: self.lesson_merges.clone(),
            pending_revisions: self.pending_revisions.clone(),
            pending_meta_lessons: self.pending_meta_lessons.clone(),
            pending_meta_learning: self.pending_meta_learning.clone(),
            meta_learning_period_count: self.meta_learning_period_count,
            meta_quota_noted: self.meta_quota_noted,
            revision_history: self.revision_history.clone(),
            second_order_deferred_at: self.second_order_deferred_at,
            last_lifecycle_run_at: self.last_lifecycle_run_at,
            lifecycle_periods: self.lifecycle_periods,
            lifecycle_failures: self.lifecycle_failures,
            lifecycle_retry_at: self.lifecycle_retry_at,
            meta_unstable_flags: self.meta_unstable_flags.clone(),
            meta_learning_records: self.meta_learning_records.clone(),
            lifecycle_records: self.lifecycle_records.clone(),
            stagnation_reviews: self.stagnation_reviews.clone(),
            mental_models: self.mental_models.clone(),
            replan_note: self.replan_note.clone(),
            last_weather: self.last_weather,
            needs_calibration: self.needs_calibration,
            needs_consolidation_v2: self.needs_consolidation_v2,
            consolidation_retries: self.consolidation_retries,
            consolidation_repair_done: self.consolidation_repair_done,
            behavior: self.behavior.clone(),
            wake: self.wake.clone(),
            streaks: self.streaks.clone(),
            folded: Folded {
                compacted: self.folded.compacted.clone(),
                compactions: self.folded.compactions,
                known_tokens: self.folded.known_tokens.clone(),
                archives: BTreeMap::new(),
            },
            shown: self.shown.clone(),
            retry_tools: self.retry_tools.clone(),
        }
    }
    pub fn push_outcome(&mut self, record: protocol::OutcomeRecordView) {
        push_bounded(&mut self.outcome_records, record, OUTCOME_RECORDS_MAX);
    }
    pub fn push_consolidation(&mut self, record: protocol::ConsolidationRecordView) {
        push_bounded(
            &mut self.consolidation_records,
            record,
            CONSOLIDATION_RECORDS_MAX,
        );
    }
    pub fn push_calibration(&mut self, record: protocol::CalibrationRecordView) {
        push_bounded(
            &mut self.calibration_records,
            record,
            CALIBRATION_RECORDS_MAX,
        );
    }
    pub fn push_meta_learning(&mut self, record: protocol::MetaLearningRecordView) {
        push_bounded(&mut self.meta_learning_records, record, META_RECORDS_MAX);
    }

    pub fn push_lifecycle(&mut self, record: protocol::LessonLifecycleRecordView) {
        push_bounded(&mut self.lifecycle_records, record, LIFECYCLE_RECORDS_MAX);
    }

    pub fn push_autopilot_thought(&mut self, thought: protocol::AutopilotThoughtView) {
        push_bounded(
            &mut self.autopilot_thoughts,
            thought,
            AUTOPILOT_THOUGHTS_MAX,
        );
    }

    pub fn push_stagnation(&mut self, review: protocol::StagnationReviewView) {
        push_bounded(&mut self.stagnation_reviews, review, 5);
    }

    pub fn queue_lesson_revision(&mut self, mut revision: protocol::LessonRevisionView) {
        revision.lesson_id = self.canonical_lesson_id(&revision.lesson_id);
        revision.merge_with = revision
            .merge_with
            .iter()
            .map(|id| self.canonical_lesson_id(id))
            .filter(|id| id != &revision.lesson_id)
            .collect();
        push_bounded(&mut self.pending_revisions, revision, 8);
    }

    pub fn note_survival_neglect(&mut self) -> u32 {
        self.survival_neglect_streak = self.survival_neglect_streak.saturating_add(1);
        self.survival_neglect_streak
    }

    pub fn queue_survival_secondary(
        &mut self,
        lesson_id: &str,
        outcome_id: &str,
        at: f64,
        consolidate: bool,
    ) {
        let text = self
            .lessons
            .get(lesson_id)
            .map(|lesson| lesson.text.clone())
            .unwrap_or_else(|| "生存情境下误用了教训".into());
        self.add_pending_lesson_weighted(&text, outcome_id, at, true, 0.5);
        self.queue_lesson_revision(protocol::LessonRevisionView {
            lesson_id: lesson_id.into(),
            action: protocol::LessonRevisionAction::Weaken,
            source: protocol::LessonRevisionSource::Consolidation,
            new_applicable_when: Vec::new(),
            new_not_applicable_when: Vec::new(),
            new_text: None,
            split_into: Vec::new(),
            merge_with: Vec::new(),
            new_confidence: None,
            rationale: "生存紧急时误用，等待整理统一处理".into(),
            evidence: vec![outcome_id.into()],
            survival_context: true,
        });
        if consolidate {
            self.needs_consolidation_v2 = true;
        }
    }

    pub fn queue_meta_lesson(&mut self, lesson: protocol::LessonView) {
        push_bounded(&mut self.pending_meta_lessons, lesson, 8);
    }

    pub fn queue_meta_learning(
        &mut self,
        lesson_id: &str,
        signal: protocol::MisapplicationSignalView,
        outcome_id: &str,
        at: f64,
    ) {
        if lesson_id.trim().is_empty() {
            return;
        }
        if self
            .pending_meta_learning
            .iter()
            .any(|pending| pending.lesson_id == lesson_id && pending.outcome_id == outcome_id)
        {
            return;
        }
        push_bounded(
            &mut self.pending_meta_learning,
            PendingMetaLearning {
                lesson_id: lesson_id.into(),
                signal,
                outcome_id: outcome_id.into(),
                created_at: at,
            },
            PENDING_META_TRIGGERS_MAX,
        );
    }

    pub fn take_meta_learning(&mut self) -> Option<PendingMetaLearning> {
        (!self.pending_meta_learning.is_empty()).then(|| self.pending_meta_learning.remove(0))
    }

    pub fn meta_learning_quota_available(&self, max: u32) -> bool {
        max > 0 && self.meta_learning_period_count < max
    }

    pub fn note_meta_learning_started(&mut self) {
        self.meta_learning_period_count = self.meta_learning_period_count.saturating_add(1);
    }

    pub fn reset_meta_learning_period(&mut self) {
        self.meta_learning_period_count = 0;
        self.meta_quota_noted = false;
        // 每周期成功数随周期清零；元学习门槛改看 lifetime_successful_outcomes，终身累计，不在这里清。
        self.behavior.successful_outcomes = 0;
    }

    pub fn requeue_meta_learning(&mut self, pending: PendingMetaLearning) {
        push_bounded(
            &mut self.pending_meta_learning,
            pending,
            PENDING_META_TRIGGERS_MAX,
        );
    }

    pub fn push_revision_history(&mut self, record: protocol::LessonRevisionRecordView) {
        push_bounded(&mut self.revision_history, record, REVISION_HISTORY_MAX);
    }

    pub fn push_memory_candidate(&mut self, candidate: MemoryCandidate) {
        push_bounded(
            &mut self.memory_candidates,
            candidate,
            MEMORY_CANDIDATES_MAX,
        );
    }

    pub fn apply_consolidation_v2(
        &mut self,
        period_summary: &str,
        new_lessons: Vec<protocol::LessonView>,
        revisions: Vec<protocol::LessonRevisionView>,
        meta_lessons: Vec<protocol::LessonView>,
        mut usage_updates: Vec<protocol::LessonUsageUpdateView>,
        at: f64,
    ) -> protocol::ConsolidationRecordView {
        // 世界观护栏进学习管道：否认身份锚点的教训写不进教训库，整理记录只留真正写进去的。
        let guard = crate::worldview::WorldviewGuard {
            anchors: self.worldview_anchors.clone(),
        };
        let new_lessons: Vec<protocol::LessonView> = new_lessons
            .into_iter()
            .filter(|lesson| {
                !matches!(
                    guard.assess(&lesson.text),
                    crate::worldview::GuardOutcome::Reject(_)
                )
            })
            .collect();
        let meta_lessons: Vec<protocol::LessonView> = meta_lessons
            .into_iter()
            .filter(|lesson| {
                !matches!(
                    guard.assess(&lesson.text),
                    crate::worldview::GuardOutcome::Reject(_)
                )
            })
            .collect();
        for lesson in new_lessons.iter() {
            self.lessons
                .insert(lesson.lesson_id.clone(), lesson.clone());
        }
        for mut lesson in meta_lessons.iter().cloned() {
            lesson.origin = protocol::LessonOrigin::Meta;
            self.lessons.insert(lesson.lesson_id.clone(), lesson);
        }
        let mut pending = std::mem::take(&mut self.pending_revisions);
        let mut incoming = revisions.clone();
        for revision in &mut incoming {
            revision.source = protocol::LessonRevisionSource::Consolidation;
        }
        pending.extend(incoming.iter().cloned());
        let mut history = Vec::new();
        for revision in pending {
            history.push(self.apply_lesson_revision(revision, at));
        }
        for update in &mut usage_updates {
            update.lesson_id = self.canonical_lesson_id(&update.lesson_id);
        }
        for update in &usage_updates {
            let Some(lesson) = self.lessons.get_mut(&update.lesson_id) else {
                continue;
            };
            lesson.usage_stats.helpful = lesson.usage_stats.helpful.saturating_add(update.helpful);
            lesson.usage_stats.neutral = lesson.usage_stats.neutral.saturating_add(update.neutral);
            lesson.usage_stats.harmful = lesson.usage_stats.harmful.saturating_add(update.harmful);
            if let Some(status) = update.new_status {
                // Supported 只能靠证据积累，不许整理统计一句话升上去。
                let to_supported = status == protocol::LessonStatus::Supported
                    && matches!(
                        lesson.status,
                        protocol::LessonStatus::Candidate | protocol::LessonStatus::Weakened
                    )
                    && (lesson.usage_stats.helpful >= 2 || lesson.evidence_for.len() >= 2);
                if to_supported
                    || lesson_transition_allowed(
                        lesson.status,
                        status,
                        LessonTransitionPath::Consolidation,
                    )
                {
                    lesson.status = status;
                    if status != protocol::LessonStatus::Unstable {
                        self.meta_unstable_flags.remove(&update.lesson_id);
                    }
                }
            }
            lesson.updated_at = at;
        }
        for update in &usage_updates {
            self.record_lesson_usage_consolidation(update, at);
        }
        self.pending_meta_lessons.clear();
        self.pending_lessons.clear();
        self.memory_candidates.clear();
        self.needs_consolidation_v2 = false;
        self.consolidation_retries = 0;
        self.consolidation_repair_done = false;
        self.note_consolidation_period();
        self.reset_meta_learning_period();
        if !new_lessons.is_empty()
            || !revisions.is_empty()
            || !meta_lessons.is_empty()
            || !usage_updates.is_empty()
        {
            // 二阶整理实际改动了教训，紧接着做一次人格校准。
            self.needs_calibration = true;
        }
        // 知识生命周期维护：闲置教训渐进淡忘，旧的次要长期记忆退出检索。
        self.decay_unused_lessons(at);
        self.memory.forget_stale(at);
        self.prune_lessons(at);
        let lessons = new_lessons
            .iter()
            .map(|lesson| protocol::ConsolidatedLessonView {
                text: lesson.text.clone(),
                evidence: String::new(),
                confidence: lesson.confidence,
                tags: Vec::new(),
            })
            .collect();
        let record = protocol::ConsolidationRecordView {
            sim_minutes: at,
            clock: kernel::clock_string(at),
            period_summary: period_summary.into(),
            lessons,
            new_lessons,
            lesson_revisions: revisions,
            meta_lessons,
            usage_updates,
            revision_history: history,
            relationship_updates: Vec::new(),
            self_model: self.self_model.clone(),
            goal_adjustment: self.pending_goal_adjustment.clone(),
        };
        self.push_consolidation(record.clone());
        record
    }

    pub fn note_consolidation_period(&mut self) {
        self.lifecycle_periods = self.lifecycle_periods.saturating_add(1);
    }

    pub fn lifecycle_due(&self, periods: u32) -> bool {
        periods > 0 && self.lifecycle_periods >= periods
    }

    pub fn lifecycle_time_due(&self, now: f64, minutes: f64, periods: u32) -> bool {
        if now < self.lifecycle_retry_at {
            return false;
        }
        let last = self.last_lifecycle_run_at.unwrap_or(0.0);
        let elapsed = now - last >= minutes;
        elapsed || self.lifecycle_due(periods)
    }

    /// 教训生命周期审计值不值得做：教训库里有条目、有不稳定标记或有待审的修正，
    /// 而且相比上次审计有了新变化。全空或没变化就没有新东西可学，跳过这一轮审计。
    pub fn lifecycle_audit_pending(&self) -> bool {
        let worthwhile = !self.lessons.is_empty()
            || !self.meta_unstable_flags.is_empty()
            || !self.pending_lessons.is_empty()
            || !self.pending_revisions.is_empty()
            || !self.pending_meta_lessons.is_empty();
        worthwhile && self.lifecycle_signature() != self.lifecycle_last_signature
    }

    /// 当前教训库内容的摘要：每条教训的状态、置信度、更新时间与使用评估，
    /// 加上不稳定标记和待审条目数。与上次审计时相同说明没有新东西可审计。
    pub fn lifecycle_signature(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::hash::DefaultHasher::new();
        self.lessons.len().hash(&mut hasher);
        for (id, lesson) in &self.lessons {
            id.hash(&mut hasher);
            format!("{:?}", lesson.status).hash(&mut hasher);
            lesson.confidence.to_bits().hash(&mut hasher);
            lesson.updated_at.to_bits().hash(&mut hasher);
            lesson.speculative.hash(&mut hasher);
            lesson.usage_stats.helpful.hash(&mut hasher);
            lesson.usage_stats.neutral.hash(&mut hasher);
            lesson.usage_stats.harmful.hash(&mut hasher);
        }
        for flag in &self.meta_unstable_flags {
            flag.hash(&mut hasher);
        }
        self.pending_lessons.len().hash(&mut hasher);
        self.pending_revisions.len().hash(&mut hasher);
        self.pending_meta_lessons.len().hash(&mut hasher);
        hasher.finish()
    }

    pub fn note_lifecycle_failed(&mut self, now: f64) {
        self.lifecycle_failures = self.lifecycle_failures.saturating_add(1);
        let delay = (self.lifecycle_failures as f64 * 10.0).min(120.0);
        self.lifecycle_retry_at = now + delay;
    }

    pub fn apply_lesson_lifecycle(
        &mut self,
        period_summary: &str,
        transitions: Vec<crate::growth::LessonTransition>,
        at: f64,
    ) -> protocol::LessonLifecycleRecordView {
        let mut views = Vec::new();
        let mut retired = Vec::new();
        let mut revived = Vec::new();
        let mut unstable = Vec::new();
        for transition in transitions {
            let Some(lesson) = self.lessons.get_mut(&transition.lesson_id) else {
                continue;
            };
            let from = lesson.status;
            if from == transition.to_status {
                continue;
            }
            if !lesson_transition_allowed(
                from,
                transition.to_status,
                LessonTransitionPath::Lifecycle,
            ) {
                continue;
            }
            lesson.status = transition.to_status;
            lesson.updated_at = at;
            if transition.to_status == protocol::LessonStatus::Unstable {
                self.meta_unstable_flags
                    .insert(transition.lesson_id.clone());
                unstable.push(transition.lesson_id.clone());
            } else {
                self.meta_unstable_flags.remove(&transition.lesson_id);
            }
            if transition.to_status == protocol::LessonStatus::Retired {
                retired.push(transition.lesson_id.clone());
            }
            if from == protocol::LessonStatus::Retired
                && transition.to_status != protocol::LessonStatus::Retired
            {
                revived.push(transition.lesson_id.clone());
            }
            views.push(protocol::LessonTransitionView {
                lesson_id: transition.lesson_id,
                from_status: from,
                to_status: transition.to_status,
                reason: transition.reason,
                evidence: transition.evidence,
            });
        }
        let record = protocol::LessonLifecycleRecordView {
            sim_minutes: at,
            clock: kernel::clock_string(at),
            period_summary: period_summary.into(),
            transitions: views,
            retired_lessons: retired,
            revived_lessons: revived,
            unstable_lessons: unstable,
        };
        self.last_lifecycle_run_at = Some(at);
        self.lifecycle_periods = 0;
        self.lifecycle_failures = 0;
        self.lifecycle_retry_at = 0.0;
        self.lifecycle_last_signature = self.lifecycle_signature();
        self.reset_meta_learning_period();
        self.prune_lessons(at);
        self.push_lifecycle(record.clone());
        record
    }

    pub fn candidate_lessons_from_pending(
        &mut self,
        at: f64,
        accelerate: bool,
    ) -> Vec<protocol::LessonView> {
        let mut pending = self.pending_lessons.clone();
        pending.sort_by(|a, b| {
            b.repeated
                .cmp(&a.repeated)
                .then(b.created_at.total_cmp(&a.created_at))
        });
        let mut created = Vec::new();
        for lesson in pending {
            if !is_actionable_lesson(&lesson.text) {
                continue;
            }
            if let Some(id) = self
                .lessons
                .iter()
                .find(|(_, existing)| lesson_similar(&existing.text, &lesson.text))
                .map(|(id, _)| id.clone())
            {
                if accelerate {
                    self.add_lesson_evidence_accelerated(
                        &id,
                        &lesson.source_outcome_id,
                        lesson.created_at,
                        at,
                    );
                } else {
                    self.add_lesson_evidence(&id, &lesson.source_outcome_id, lesson.created_at, at);
                }
                continue;
            }
            if created
                .iter()
                .any(|existing: &protocol::LessonView| lesson_similar(&existing.text, &lesson.text))
                || created.len() >= 3
            {
                continue;
            }
            // 分钟取整进 ID：浮点尾数会原样露在角色卡的教训 ID 上。
            let id = self.unique_lesson_id(&format!(
                "lesson:pending:{}:{}",
                at.round() as i64,
                created.len() + 1
            ));
            created.push(protocol::LessonView {
                lesson_id: id,
                text: lesson.text.chars().take(160).collect(),
                applicable_when: Vec::new(),
                not_applicable_when: Vec::new(),
                confidence: 0.3 * lesson.importance.clamp(0.0, 1.0),
                evidence_for: vec![evidence_ref(
                    &lesson.source_outcome_id,
                    lesson.created_at,
                    "条件待补充",
                )],
                evidence_against: Vec::new(),
                usage_stats: Default::default(),
                status: protocol::LessonStatus::Candidate,
                created_at: at,
                updated_at: at,
                parent_lesson_id: None,
                generation: 0,
                origin: protocol::LessonOrigin::Direct,
                speculative: true,
            });
        }
        created
    }

    pub fn add_lesson_evidence(&mut self, lesson_id: &str, outcome_id: &str, tick: f64, at: f64) {
        let lesson_id = self.canonical_lesson_id(lesson_id);
        let Some(lesson) = self.lessons.get_mut(&lesson_id) else {
            return;
        };
        push_evidence(
            &mut lesson.evidence_for,
            evidence_ref(outcome_id, tick, "重复经验补充"),
        );
        lesson.updated_at = at;
        if lesson.status == protocol::LessonStatus::Candidate && lesson.evidence_for.len() >= 2 {
            lesson.status = protocol::LessonStatus::Supported;
            lesson.confidence = lesson.confidence.max(0.5);
        }
    }

    pub fn add_lesson_evidence_accelerated(
        &mut self,
        lesson_id: &str,
        outcome_id: &str,
        tick: f64,
        at: f64,
    ) {
        let lesson_id = self.canonical_lesson_id(lesson_id);
        let Some(lesson) = self.lessons.get_mut(&lesson_id) else {
            return;
        };
        push_evidence(
            &mut lesson.evidence_for,
            evidence_ref(outcome_id, tick, "重复经验补充"),
        );
        lesson.updated_at = at;
        if lesson.status == protocol::LessonStatus::Candidate
            && lesson.evidence_for.len() >= 2
            && lesson.usage_stats.harmful <= 1
        {
            lesson.status = protocol::LessonStatus::Supported;
            lesson.confidence = lesson.confidence.max(0.5);
        }
    }

    pub fn promote_matured_candidates(&mut self, now: f64, grace_minutes: f64) -> usize {
        let mut promoted = 0;
        for lesson in self.lessons.values_mut() {
            // 候选转正要等到真正被用过：至少有一次「有用」或「中性」的使用反馈，
            // 避免从没被引用过的教训仅靠时间流逝就升级为已支持。
            let used = lesson
                .usage_stats
                .helpful
                .saturating_add(lesson.usage_stats.neutral);
            if lesson.status == protocol::LessonStatus::Candidate
                && now - lesson.created_at >= grace_minutes
                && lesson.evidence_against.is_empty()
                && lesson.usage_stats.harmful == 0
                && used >= 1
            {
                lesson.status = protocol::LessonStatus::Supported;
                lesson.confidence = lesson.confidence.max(0.5);
                lesson.updated_at = now;
                promoted += 1;
            }
        }
        promoted
    }

    pub fn record_lesson_usage_feedback(
        &mut self,
        view: &protocol::ActionReflectionView,
        at: f64,
        request_id: u64,
    ) {
        let usage = |lesson_id: &str| {
            view.lesson_usage_plan
                .iter()
                .find(|plan| plan.lesson_id == lesson_id)
                .map(|plan| plan.usage)
        };
        for lesson in &view.referenced_lessons {
            let verdict = view
                .lesson_applicability
                .iter()
                .find(|item| item.lesson_id == lesson.lesson_id)
                .map_or(protocol::LessonApplicabilityVerdict::Uncertain, |item| {
                    item.verdict
                });
            self.push_lesson_usage(protocol::LessonUsageRecordView {
                lesson_id: self.canonical_lesson_id(&lesson.lesson_id),
                source: protocol::LessonUsageSource::Pre,
                verdict,
                usage: usage(&lesson.lesson_id),
                effect: None,
                outcome_id: format!("pre:{request_id}"),
                note: String::new(),
                sim_minutes: at,
                clock: kernel::clock_string(at),
            });
        }
    }

    pub fn record_lesson_usage_post(
        &mut self,
        lesson_id: &str,
        effect: protocol::LessonEffect,
        outcome_id: &str,
        at: f64,
        note: &str,
        request_id: u64,
    ) {
        let lesson_id = self.canonical_lesson_id(lesson_id);
        let verdict = self
            .lesson_usage_feedback
            .iter()
            .rev()
            .find(|record| {
                record.lesson_id == lesson_id
                    && record.source == protocol::LessonUsageSource::Pre
                    && record.outcome_id == format!("pre:{request_id}")
            })
            .map_or(protocol::LessonApplicabilityVerdict::Uncertain, |record| {
                record.verdict
            });
        self.push_lesson_usage(protocol::LessonUsageRecordView {
            lesson_id,
            source: protocol::LessonUsageSource::Post,
            verdict,
            usage: None,
            effect: Some(effect),
            outcome_id: outcome_id.into(),
            note: note.chars().take(120).collect(),
            sim_minutes: at,
            clock: kernel::clock_string(at),
        });
    }

    pub fn record_lesson_usage_consolidation(
        &mut self,
        update: &protocol::LessonUsageUpdateView,
        at: f64,
    ) {
        let effect = if update.harmful > 0 {
            Some(protocol::LessonEffect::Harmful)
        } else if update.helpful > 0 {
            Some(protocol::LessonEffect::Helpful)
        } else if update.neutral > 0 {
            Some(protocol::LessonEffect::Neutral)
        } else {
            None
        };
        self.push_lesson_usage(protocol::LessonUsageRecordView {
            lesson_id: self.canonical_lesson_id(&update.lesson_id),
            source: protocol::LessonUsageSource::Consolidation,
            verdict: protocol::LessonApplicabilityVerdict::Uncertain,
            usage: None,
            effect,
            outcome_id: String::new(),
            note: format!(
                "整理汇总：有用 {} / 一般 {} / 不利 {}",
                update.helpful, update.neutral, update.harmful
            ),
            sim_minutes: at,
            clock: kernel::clock_string(at),
        });
    }

    fn push_lesson_usage(&mut self, record: protocol::LessonUsageRecordView) {
        if record.lesson_id.trim().is_empty() {
            return;
        }
        if let Some(last) = self.lesson_usage_feedback.last() {
            if last.lesson_id == record.lesson_id
                && last.source == record.source
                && last.outcome_id == record.outcome_id
                && last.effect == record.effect
            {
                return;
            }
        }
        push_bounded(
            &mut self.lesson_usage_feedback,
            record,
            LESSON_USAGE_RECORDS_MAX,
        );
    }

    pub fn revision_allowed(&self, revision: &protocol::LessonRevisionView) -> Result<(), String> {
        let lesson = self
            .lessons
            .get(&revision.lesson_id)
            .ok_or_else(|| "lesson_id 不存在".to_string())?;
        if revision.action == protocol::LessonRevisionAction::NoChange {
            return Ok(());
        }
        if revision.action == protocol::LessonRevisionAction::Retire {
            return (lesson.status != protocol::LessonStatus::Retired)
                .then_some(())
                .ok_or_else(|| "已退休的教训不能再次退休".into());
        }
        if matches!(
            lesson.status,
            protocol::LessonStatus::Rejected | protocol::LessonStatus::Retired
        ) {
            return Err("教训状态不允许这类修正".into());
        }
        // 世界观护栏进学习管道：修正要写进教训库的文本否认身份锚点时，整条修正跳过并留原因。
        let guard = crate::worldview::WorldviewGuard {
            anchors: self.worldview_anchors.clone(),
        };
        let written: Vec<&str> = match revision.action {
            protocol::LessonRevisionAction::Refine | protocol::LessonRevisionAction::Merge => {
                revision
                    .new_text
                    .iter()
                    .map(String::as_str)
                    .filter(|text| !text.trim().is_empty())
                    .collect()
            }
            protocol::LessonRevisionAction::Split => revision
                .split_into
                .iter()
                .map(String::as_str)
                .filter(|text| !text.trim().is_empty())
                .collect(),
            _ => Vec::new(),
        };
        if written.iter().any(|text| {
            matches!(
                guard.assess(text),
                crate::worldview::GuardOutcome::Reject(_)
            )
        }) {
            return Err("文本否认身份锚点，世界观护栏拦截".into());
        }
        if revision.action == protocol::LessonRevisionAction::Merge {
            // 文本、条件、把握和并入目标全都没改的合并是空转：跳过并留原因，
            // 不把原教训退休再克隆一条一模一样的出来。
            let text_unchanged = revision
                .new_text
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(|text| text.chars().take(160).collect::<String>() == lesson.text)
                .unwrap_or(true);
            let same_conditions =
                |new: &[protocol::LessonConditionView], old: &[protocol::LessonConditionView]| {
                    new.is_empty() || new == old
                };
            if text_unchanged
                && revision.merge_with.is_empty()
                && revision.new_confidence.is_none()
                && same_conditions(&revision.new_applicable_when, &lesson.applicable_when)
                && same_conditions(
                    &revision.new_not_applicable_when,
                    &lesson.not_applicable_when,
                )
            {
                return Err("合并没有产生变化：文本、适用条件与并入目标都没有改动".into());
            }
        }
        Ok(())
    }

    fn apply_lesson_revision(
        &mut self,
        mut revision: protocol::LessonRevisionView,
        at: f64,
    ) -> protocol::LessonRevisionRecordView {
        revision.lesson_id = self.canonical_lesson_id(&revision.lesson_id);
        let target_id = revision.lesson_id.clone();
        let mut seen_merge = BTreeSet::new();
        revision.merge_with = revision
            .merge_with
            .iter()
            .map(|id| self.canonical_lesson_id(id))
            .filter(|id| *id != target_id && seen_merge.insert(id.clone()))
            .collect();
        let before = self.lessons.get(&revision.lesson_id).map(snapshot_lesson);
        let error = self.revision_allowed(&revision).err();
        if let Some(reason) = error {
            let record = revision_record(
                &revision,
                at,
                protocol::LessonRevisionStatus::Skipped,
                before,
                None,
                reason,
            );
            self.push_revision_history(record.clone());
            return record;
        }
        let Some(mut lesson) = self.lessons.get(&revision.lesson_id).cloned() else {
            let record = revision_record(
                &revision,
                at,
                protocol::LessonRevisionStatus::Skipped,
                before,
                None,
                "lesson_id 不存在".into(),
            );
            self.push_revision_history(record.clone());
            return record;
        };
        lesson.updated_at = at;
        lesson.generation = lesson.generation.saturating_add(1);
        lesson.speculative = revision.evidence.is_empty();
        let mut merged_into: Option<String> = None;
        match revision.action {
            protocol::LessonRevisionAction::Refine => {
                if let Some(text) = revision
                    .new_text
                    .clone()
                    .filter(|text| !text.trim().is_empty())
                {
                    lesson.text = text.chars().take(160).collect();
                }
                if !revision.new_applicable_when.is_empty()
                    || !revision.new_not_applicable_when.is_empty()
                {
                    lesson.applicable_when = revision.new_applicable_when.clone();
                    lesson.not_applicable_when = revision.new_not_applicable_when.clone();
                }
                if let Some(confidence) = revision.new_confidence {
                    lesson.confidence = confidence.clamp(0.0, 1.0);
                }
            }
            protocol::LessonRevisionAction::Weaken => {
                lesson.confidence = revision
                    .new_confidence
                    .unwrap_or((lesson.confidence - 0.1).max(0.0))
                    .clamp(0.0, 1.0);
                lesson.status = protocol::LessonStatus::Weakened;
            }
            protocol::LessonRevisionAction::Retire => {
                lesson.status = protocol::LessonStatus::Retired;
            }
            protocol::LessonRevisionAction::Split => {
                lesson.status = protocol::LessonStatus::Retired;
                for (index, text) in revision.split_into.iter().enumerate() {
                    let text = text.trim();
                    if text.is_empty() {
                        continue;
                    }
                    let id = self.unique_lesson_id(&format!("{}:s{}", lesson.lesson_id, index + 1));
                    let parent_mode = self.lesson_modes.get(&lesson.lesson_id).cloned();
                    self.lessons.insert(
                        id.clone(),
                        protocol::LessonView {
                            lesson_id: id.clone(),
                            text: text.chars().take(160).collect(),
                            applicable_when: revision.new_applicable_when.clone(),
                            not_applicable_when: revision.new_not_applicable_when.clone(),
                            confidence: lesson.confidence,
                            evidence_for: Vec::new(),
                            evidence_against: Vec::new(),
                            usage_stats: Default::default(),
                            status: protocol::LessonStatus::Candidate,
                            created_at: at,
                            updated_at: at,
                            parent_lesson_id: Some(lesson.lesson_id.clone()),
                            generation: lesson.generation,
                            origin: lesson.origin,
                            speculative: revision.evidence.is_empty(),
                        },
                    );
                    if let Some(mode) = parent_mode {
                        self.lesson_modes.insert(id, mode);
                    }
                }
            }
            protocol::LessonRevisionAction::Merge => {
                let mut merged_from = vec![lesson.lesson_id.clone()];
                for id in &revision.merge_with {
                    if self.lessons.contains_key(id) && !merged_from.contains(id) {
                        merged_from.push(id.clone());
                    }
                }
                let mut inherited_usage = protocol::LessonUsageStatsView::default();
                let mut parent_mode = self.lesson_modes.get(&lesson.lesson_id).cloned();
                let mut unapplied_total = 0u32;
                for old_id in &merged_from {
                    if let Some(other) = self.lessons.get(old_id) {
                        inherited_usage.referenced = inherited_usage
                            .referenced
                            .saturating_add(other.usage_stats.referenced);
                        inherited_usage.helpful = inherited_usage
                            .helpful
                            .saturating_add(other.usage_stats.helpful);
                        inherited_usage.neutral = inherited_usage
                            .neutral
                            .saturating_add(other.usage_stats.neutral);
                        inherited_usage.harmful = inherited_usage
                            .harmful
                            .saturating_add(other.usage_stats.harmful);
                        inherited_usage.last_referenced_at = match (
                            inherited_usage.last_referenced_at,
                            other.usage_stats.last_referenced_at,
                        ) {
                            (Some(a), Some(b)) => Some(a.max(b)),
                            (a, b) => a.or(b),
                        };
                    }
                    if parent_mode.is_none() {
                        parent_mode = self.lesson_modes.get(old_id).cloned();
                    }
                    unapplied_total = unapplied_total
                        .saturating_add(self.lesson_unapplied.remove(old_id).unwrap_or(0));
                    self.lesson_modes.remove(old_id);
                }
                for id in &revision.merge_with {
                    if let Some(other) = self.lessons.get_mut(id) {
                        other.status = protocol::LessonStatus::Retired;
                        other.updated_at = at;
                    }
                }
                lesson.status = protocol::LessonStatus::Retired;
                let text = revision
                    .new_text
                    .clone()
                    .filter(|text| !text.trim().is_empty())
                    .unwrap_or_else(|| lesson.text.clone());
                let id = self.unique_lesson_id(&format!("{}:merged", lesson.lesson_id));
                self.lessons.insert(
                    id.clone(),
                    protocol::LessonView {
                        lesson_id: id.clone(),
                        text: text.chars().take(160).collect(),
                        // 修正没写新条件时沿用原教训的条件，别让合并悄悄清掉适用/反例情境。
                        applicable_when: if revision.new_applicable_when.is_empty() {
                            lesson.applicable_when.clone()
                        } else {
                            revision.new_applicable_when.clone()
                        },
                        not_applicable_when: if revision.new_not_applicable_when.is_empty() {
                            lesson.not_applicable_when.clone()
                        } else {
                            revision.new_not_applicable_when.clone()
                        },
                        confidence: revision
                            .new_confidence
                            .unwrap_or(lesson.confidence)
                            .clamp(0.0, 1.0),
                        evidence_for: Vec::new(),
                        evidence_against: Vec::new(),
                        usage_stats: inherited_usage,
                        status: protocol::LessonStatus::Candidate,
                        created_at: at,
                        updated_at: at,
                        parent_lesson_id: Some(lesson.lesson_id.clone()),
                        generation: lesson.generation,
                        origin: lesson.origin,
                        speculative: revision.evidence.is_empty(),
                    },
                );
                for target in self.lesson_merges.values_mut() {
                    if merged_from.contains(target) {
                        *target = id.clone();
                    }
                }
                for old_id in &merged_from {
                    self.lesson_merges.insert(old_id.clone(), id.clone());
                }
                if unapplied_total > 0 {
                    self.lesson_unapplied
                        .insert(id.clone(), unapplied_total.min(99));
                }
                if let Some(mode) = parent_mode {
                    self.lesson_modes.insert(id.clone(), mode);
                }
                merged_into = Some(id);
            }
            protocol::LessonRevisionAction::NoChange => {
                lesson.speculative = true;
            }
        }
        if lesson.status != protocol::LessonStatus::Unstable {
            self.meta_unstable_flags.remove(&lesson.lesson_id);
        } else if !revision.evidence.is_empty()
            && matches!(
                revision.action,
                protocol::LessonRevisionAction::Refine
                    | protocol::LessonRevisionAction::Split
                    | protocol::LessonRevisionAction::Merge
            )
        {
            // 带证据的修正让「元学习判它不稳」的教训重新按候选验证。
            lesson.status = protocol::LessonStatus::Candidate;
            self.meta_unstable_flags.remove(&lesson.lesson_id);
        }
        self.lessons.insert(lesson.lesson_id.clone(), lesson);
        let after_id = merged_into.as_deref().unwrap_or(&revision.lesson_id);
        let after = self.lessons.get(after_id).map(snapshot_lesson);
        let record = revision_record(
            &revision,
            at,
            protocol::LessonRevisionStatus::Applied,
            before,
            after,
            revision.rationale.clone(),
        );
        self.push_revision_history(record.clone());
        record
    }

    pub(crate) fn unique_lesson_id(&self, base: &str) -> String {
        if !self.lessons.contains_key(base) {
            return base.to_string();
        }
        let mut index = 2;
        loop {
            let id = format!("{base}:{index}");
            if !self.lessons.contains_key(&id) {
                return id;
            }
            index += 1;
        }
    }

    /// 记一条已学到但尚未执行的教训；相似教训只增加 repeated。
    pub fn add_pending_lesson(&mut self, text: &str, source_outcome_id: &str, now: f64) {
        self.add_pending_lesson_weighted(text, source_outcome_id, now, false, 1.0);
    }

    pub fn add_pending_lesson_weighted(
        &mut self,
        text: &str,
        source_outcome_id: &str,
        now: f64,
        survival_context: bool,
        importance: f64,
    ) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        // 世界观护栏进学习管道：待审教训会进整理提示，否认身份锚点的不进队列。
        let guard = crate::worldview::WorldviewGuard {
            anchors: self.worldview_anchors.clone(),
        };
        if matches!(
            guard.assess(text),
            crate::worldview::GuardOutcome::Reject(_)
        ) {
            return;
        }
        if let Some(existing) = self
            .pending_lessons
            .iter_mut()
            .find(|lesson| lesson_similar(&lesson.text, text))
        {
            existing.repeated = existing.repeated.saturating_add(1);
            existing.survival_context |= survival_context;
            existing.importance = existing.importance.min(importance);
            return;
        }
        self.pending_lessons.push(PendingLesson {
            text: text.chars().take(120).collect(),
            source_outcome_id: source_outcome_id.into(),
            created_at: now,
            applied: false,
            applied_at: None,
            repeated: 1,
            survival_context,
            importance,
        });
        while self.pending_lessons.len() > PENDING_LESSONS_MAX {
            let Some(oldest) = self
                .pending_lessons
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    a.repeated
                        .cmp(&b.repeated)
                        .then(a.created_at.total_cmp(&b.created_at))
                })
                .map(|(index, _)| index)
            else {
                break;
            };
            self.pending_lessons.remove(oldest);
        }
    }

    pub fn record_lesson_effect(
        &mut self,
        lesson_id: &str,
        effect: protocol::LessonEffect,
        outcome_id: &str,
        at: f64,
    ) -> bool {
        let lesson_id = self.canonical_lesson_id(lesson_id);
        let evaluated_by = self.last_model.clone();
        let Some(lesson) = self.lessons.get_mut(&lesson_id) else {
            return false;
        };
        lesson.usage_stats.evaluated_by = evaluated_by;
        match effect {
            protocol::LessonEffect::Helpful => {
                lesson.usage_stats.helpful = lesson.usage_stats.helpful.saturating_add(1);
                lesson.confidence = (lesson.confidence + 0.05).clamp(0.0, 1.0);
                if lesson.status == protocol::LessonStatus::Candidate {
                    lesson.status = protocol::LessonStatus::Supported;
                }
                push_evidence(
                    &mut lesson.evidence_for,
                    evidence_ref(outcome_id, at, "行动结果支持"),
                );
            }
            protocol::LessonEffect::Harmful => {
                lesson.usage_stats.harmful = lesson.usage_stats.harmful.saturating_add(1);
                lesson.confidence = (lesson.confidence - 0.1).clamp(0.0, 1.0);
                if matches!(
                    lesson.status,
                    protocol::LessonStatus::Candidate | protocol::LessonStatus::Supported
                ) {
                    lesson.status = protocol::LessonStatus::Weakened;
                }
                push_evidence(
                    &mut lesson.evidence_against,
                    evidence_ref(outcome_id, at, "行动结果不利"),
                );
            }
            protocol::LessonEffect::Neutral => {
                lesson.usage_stats.neutral = lesson.usage_stats.neutral.saturating_add(1);
            }
            protocol::LessonEffect::Unknown => {}
        }
        lesson.updated_at = at;
        let helpful = effect == protocol::LessonEffect::Helpful;
        if helpful {
            self.decay_lesson_unapplied(&lesson_id);
        }
        true
    }

    pub fn record_lesson_effect_accelerated(
        &mut self,
        lesson_id: &str,
        effect: protocol::LessonEffect,
        outcome_id: &str,
        counts_as_evidence: bool,
        at: f64,
    ) -> bool {
        let lesson_id = self.canonical_lesson_id(lesson_id);
        let evaluated_by = self.last_model.clone();
        let Some(lesson) = self.lessons.get_mut(&lesson_id) else {
            return false;
        };
        lesson.usage_stats.evaluated_by = evaluated_by;
        match effect {
            protocol::LessonEffect::Helpful => {
                lesson.usage_stats.helpful = lesson.usage_stats.helpful.saturating_add(1);
                if counts_as_evidence {
                    lesson.confidence = (lesson.confidence + 0.05).clamp(0.0, 1.0);
                    push_evidence(
                        &mut lesson.evidence_for,
                        evidence_ref(outcome_id, at, "行动结果支持"),
                    );
                    if lesson.status == protocol::LessonStatus::Candidate
                        && lesson.evidence_for.len() >= 2
                        && lesson.usage_stats.harmful <= 1
                    {
                        lesson.status = protocol::LessonStatus::Supported;
                        lesson.confidence = lesson.confidence.max(0.5);
                    }
                }
            }
            protocol::LessonEffect::Harmful => {
                lesson.usage_stats.harmful = lesson.usage_stats.harmful.saturating_add(1);
                lesson.confidence = (lesson.confidence - 0.1).clamp(0.0, 1.0);
                push_evidence(
                    &mut lesson.evidence_against,
                    evidence_ref(outcome_id, at, "行动结果不利"),
                );
                if matches!(
                    lesson.status,
                    protocol::LessonStatus::Candidate | protocol::LessonStatus::Supported
                ) {
                    lesson.status = protocol::LessonStatus::Weakened;
                }
            }
            protocol::LessonEffect::Neutral => {
                lesson.usage_stats.neutral = lesson.usage_stats.neutral.saturating_add(1);
            }
            protocol::LessonEffect::Unknown => {}
        }
        lesson.updated_at = at;
        let helpful = effect == protocol::LessonEffect::Helpful;
        if helpful {
            self.decay_lesson_unapplied(&lesson_id);
        }
        true
    }

    /// 世界锚定：模型把教训自评成 helpful，而运行器回执显示动作客观上没成功时，世界否决这次自评——
    /// 不记模型的 helpful，改记一次中性使用、下调置信度并留下反证；模型给的理由留在调用方的痕迹里。
    /// 边界（缺反事实评估）：没有「不用这条教训会怎样」的对照，世界锚只能否决、不能验证——
    /// 动作成功时既不反向加权 helpful 自评，也不把 harmful 自评当成已被世界证实。
    pub fn anchor_lesson_effect_world(
        &mut self,
        lesson_id: &str,
        outcome_id: &str,
        at: f64,
        model_reason: &str,
    ) -> bool {
        let lesson_id = self.canonical_lesson_id(lesson_id);
        let evaluated_by = self.last_model.clone();
        let Some(lesson) = self.lessons.get_mut(&lesson_id) else {
            return false;
        };
        lesson.usage_stats.evaluated_by = evaluated_by;
        lesson.usage_stats.neutral = lesson.usage_stats.neutral.saturating_add(1);
        lesson.confidence = (lesson.confidence - LESSON_WORLD_ANCHOR_PENALTY).clamp(0.0, 1.0);
        let note = if model_reason.trim().is_empty() {
            "世界锚：动作未成功，helpful 自评被世界否决".to_string()
        } else {
            format!(
                "世界锚：动作未成功，helpful 自评被世界否决（模型理由：{}）",
                model_reason.trim()
            )
        };
        push_evidence(
            &mut lesson.evidence_against,
            evidence_ref(outcome_id, at, &note),
        );
        lesson.updated_at = at;
        true
    }

    pub fn mark_lesson_misapplied(&mut self, lesson_id: &str, outcome_id: &str, at: f64) -> bool {
        let lesson_id = self.canonical_lesson_id(lesson_id);
        let Some(lesson) = self.lessons.get_mut(&lesson_id) else {
            return false;
        };
        if matches!(
            lesson.status,
            protocol::LessonStatus::Retired | protocol::LessonStatus::Rejected
        ) {
            return false;
        }
        lesson.status = protocol::LessonStatus::Unstable;
        lesson.confidence = (lesson.confidence - 0.1).clamp(0.0, 1.0);
        lesson.updated_at = at;
        push_evidence(
            &mut lesson.evidence_against,
            evidence_ref(outcome_id, at, "被误用"),
        );
        true
    }

    pub fn active_lessons(&self, limit: usize) -> Vec<&protocol::LessonView> {
        let mut lessons: Vec<_> = self
            .lessons
            .values()
            .filter(|lesson| {
                !matches!(
                    lesson.status,
                    protocol::LessonStatus::Retired | protocol::LessonStatus::Rejected
                )
            })
            .collect();
        lessons.sort_by(|a, b| {
            b.confidence
                .total_cmp(&a.confidence)
                .then(b.updated_at.total_cmp(&a.updated_at))
        });
        lessons.truncate(limit);
        lessons
    }

    /// 从教训库里挑这次请求要注入的教训：状态过滤 + 条件判定（认得出的才判）+ 相关性排序 + 配额。
    pub fn lessons_for_context(
        &self,
        observation: &Value,
        limit: usize,
        kind: LessonContextKind,
        mode: Option<&str>,
    ) -> Vec<&protocol::LessonView> {
        if limit == 0 {
            return Vec::new();
        }
        let flat = flatten_observation(observation);
        let context = char_bigrams(&observation.to_string());
        // 焦点上下文：本轮涉及的地点、人、道具、事件对象和开放目标，比整段原文更聚焦。
        let focus = char_bigrams(&focused_lesson_context(observation, &self.goals));
        // 稀有度权重：整库范围内某个二元组出现在多少条教训里，越稀有的词越有区分度。
        let total = self.lessons.len().max(1) as f64;
        let mut doc_freq: BTreeMap<(char, char), usize> = BTreeMap::new();
        for lesson in self.lessons.values() {
            for gram in char_bigrams(&format!("{} {:?}", lesson.text, lesson.applicable_when)) {
                *doc_freq.entry(gram).or_insert(0) += 1;
            }
        }
        let idf = |gram: &(char, char)| {
            let df = doc_freq.get(gram).copied().unwrap_or(0) as f64;
            (total / (1.0 + df) + 1.0).ln()
        };
        let mut scored: Vec<(bool, f64, &protocol::LessonView)> = Vec::new();
        for lesson in self.lessons.values() {
            if !matches!(
                lesson.status,
                protocol::LessonStatus::Supported | protocol::LessonStatus::Candidate
            ) {
                continue;
            }
            if let Some(scope) = self.lesson_modes.get(&lesson.lesson_id) {
                if Some(scope.as_str()) != mode {
                    continue;
                }
            }
            if kind == LessonContextKind::Main
                && (lesson.origin == protocol::LessonOrigin::Meta
                    || (lesson.speculative
                        && lesson.applicable_when.is_empty()
                        && lesson.not_applicable_when.is_empty()))
            {
                continue;
            }
            if lesson
                .not_applicable_when
                .iter()
                .any(|condition| lesson_condition_matches(condition, &flat) == Some(true))
            {
                continue;
            }
            let condition_hit = lesson
                .applicable_when
                .iter()
                .any(|condition| lesson_condition_matches(condition, &flat) == Some(true));
            let text = format!("{} {:?}", lesson.text, lesson.applicable_when);
            let grams = char_bigrams(&text);
            let overlap = if grams.is_empty() {
                0.0
            } else {
                grams.intersection(&context).count() as f64 / grams.len() as f64
            };
            // 焦点稀有度：教训中与本轮焦点共享的词，越稀有越贴合当下；归一到 0..1 作加分。
            let shared_rarity: f64 = grams
                .iter()
                .filter(|gram| focus.contains(*gram))
                .map(&idf)
                .sum();
            let total_rarity: f64 = grams.iter().map(&idf).sum();
            let rarity = if grams.is_empty() || total_rarity <= 0.0 {
                0.0
            } else {
                (shared_rarity / total_rarity).min(1.0)
            };
            let score = f64::from(condition_hit) * 2.0 + overlap + rarity + lesson.confidence;
            scored.push((condition_hit, score, lesson));
        }
        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then(b.1.total_cmp(&a.1))
                .then(b.2.updated_at.total_cmp(&a.2.updated_at))
                .then(a.2.lesson_id.cmp(&b.2.lesson_id))
        });
        let candidate_cap = match kind {
            LessonContextKind::Main => 2,
            LessonContextKind::PreReflection => 3,
        }
        .min(limit);
        let mut picked: Vec<&protocol::LessonView> = Vec::new();
        let mut candidates = 0usize;
        for (_, _, lesson) in &scored {
            if picked.len() >= limit {
                break;
            }
            if lesson.status == protocol::LessonStatus::Candidate {
                if candidates >= candidate_cap {
                    continue;
                }
                candidates += 1;
            }
            picked.push(*lesson);
        }
        // 一条都没命中时保底带上最高置信的已支持教训，避免记忆里总也看不到经验。
        if picked.is_empty() {
            if let Some(best) = scored
                .iter()
                .filter(|(_, _, lesson)| lesson.status == protocol::LessonStatus::Supported)
                .max_by(|a, b| a.1.total_cmp(&b.1).then(b.2.lesson_id.cmp(&a.2.lesson_id)))
            {
                picked.push(best.2);
            }
        }
        picked
    }

    /// 遗忘曲线：长期没被引用、也没被新证据更新的教训，每次整理掉一点置信度。
    /// 只降置信度、不动 updated_at / last_referenced_at，避免把「刚被用过」的教训伪装成新近的；
    /// 置信度有下限，之后靠新的有用证据还能恢复。
    fn decay_unused_lessons(&mut self, at: f64) {
        for lesson in self.lessons.values_mut() {
            if matches!(
                lesson.status,
                protocol::LessonStatus::Retired | protocol::LessonStatus::Rejected
            ) {
                continue;
            }
            let last_activity = lesson
                .usage_stats
                .last_referenced_at
                .unwrap_or(lesson.updated_at)
                .max(lesson.updated_at);
            if at - last_activity >= LESSON_DECAY_AFTER_MINUTES {
                lesson.confidence = (lesson.confidence - LESSON_DECAY_STEP).max(LESSON_DECAY_FLOOR);
            }
        }
    }

    /// 教训库超过上限时按价值淘汰：退休/拒绝最先，其次弱化/不稳，再次候选，最后才动已支持的。
    /// 仍被挂起修正、元学习或待审元教训引用的不淘汰；被淘汰的教训连同悬空引用一起清掉。
    pub fn prune_lessons(&mut self, at: f64) {
        if self.lessons.len() <= LESSONS_MAX {
            return;
        }
        let pinned: BTreeSet<String> = self
            .pending_revisions
            .iter()
            .map(|revision| revision.lesson_id.clone())
            .chain(
                self.pending_meta_lessons
                    .iter()
                    .map(|lesson| lesson.lesson_id.clone()),
            )
            .chain(
                self.pending_meta_learning
                    .iter()
                    .map(|pending| pending.lesson_id.clone()),
            )
            .collect();
        let mut order: Vec<(u8, bool, f64, f64, String)> = self
            .lessons
            .values()
            .filter(|lesson| !pinned.contains(&lesson.lesson_id))
            .map(|lesson| {
                let rank = match lesson.status {
                    protocol::LessonStatus::Retired | protocol::LessonStatus::Rejected => 0,
                    protocol::LessonStatus::Unstable | protocol::LessonStatus::Weakened => 1,
                    protocol::LessonStatus::Candidate => 2,
                    protocol::LessonStatus::Supported => 3,
                };
                // 最近被引用过的教训算「还在用」，同一档里排在最后淘汰。
                let recent = lesson
                    .usage_stats
                    .last_referenced_at
                    .is_some_and(|t| at - t <= LESSON_PRUNE_PROTECT_MINUTES);
                (
                    rank,
                    recent,
                    lesson.confidence,
                    lesson.updated_at,
                    lesson.lesson_id.clone(),
                )
            })
            .collect();
        order.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then(a.1.cmp(&b.1))
                .then(a.2.total_cmp(&b.2))
                .then(a.3.total_cmp(&b.3))
                .then(a.4.cmp(&b.4))
        });
        let overflow = self.lessons.len().saturating_sub(LESSONS_MAX);
        for (rank, _, _, _, id) in order.into_iter().take(overflow) {
            let target = self.lesson_merges.get(&id).cloned();
            if let Some(target) = target {
                for value in self.lesson_merges.values_mut() {
                    if *value == id {
                        *value = target.clone();
                    }
                }
            }
            let Some(lesson) = self.lessons.remove(&id) else {
                continue;
            };
            self.meta_unstable_flags.remove(&id);
            self.lesson_modes.remove(&id);
            self.lesson_unapplied.remove(&id);
            let record = protocol::LessonRevisionRecordView {
                sim_minutes: at,
                clock: kernel::clock_string(at),
                lesson_id: id,
                action: protocol::LessonRevisionAction::Retire,
                source: protocol::LessonRevisionSource::Lifecycle,
                status: protocol::LessonRevisionStatus::Applied,
                before: Some(snapshot_lesson(&lesson)),
                after: None,
                rationale: if rank == 3 {
                    "教训库超过上限，淘汰最弱的已支持教训".into()
                } else {
                    "教训库超过上限，淘汰最弱最旧的教训".into()
                },
                evidence: Vec::new(),
                merge_with: Vec::new(),
                survival_context: false,
            };
            self.push_revision_history(record);
        }
        self.pending_meta_learning
            .retain(|pending| self.lessons.contains_key(&pending.lesson_id));
        self.pending_meta_lessons
            .retain(|lesson| self.lessons.contains_key(&lesson.lesson_id));
        self.pending_revisions
            .retain(|revision| self.lessons.contains_key(&revision.lesson_id));
        self.lesson_unapplied
            .retain(|id, _| self.lessons.contains_key(id));
        self.lesson_merges
            .retain(|old, new| self.lessons.contains_key(old) && self.lessons.contains_key(new));
    }

    /// 合并后的规范教训 ID：旧条目一律指向唯一在册条目；链路里出现环时停在最后一个。
    pub fn canonical_lesson_id(&self, lesson_id: &str) -> String {
        let mut current = lesson_id;
        let mut seen = BTreeSet::new();
        while let Some(next) = self.lesson_merges.get(current) {
            if !seen.insert(current) {
                break;
            }
            current = next;
        }
        current.to_string()
    }

    /// 当前观察下条件明确命中的直接经验教训：用于“该用未用”的确定性判断。
    pub fn applicable_lessons_for_context(
        &self,
        observation: &Value,
        kind: LessonContextKind,
        mode: Option<&str>,
    ) -> Vec<&protocol::LessonView> {
        let flat = flatten_observation(observation);
        let mut lessons: Vec<&protocol::LessonView> = self
            .lessons
            .values()
            .filter(|lesson| {
                matches!(
                    lesson.status,
                    protocol::LessonStatus::Supported | protocol::LessonStatus::Candidate
                ) && !lesson.speculative
                    && lesson.origin != protocol::LessonOrigin::Meta
            })
            .filter(|lesson| {
                self.lesson_modes
                    .get(&lesson.lesson_id)
                    .is_none_or(|scope| Some(scope.as_str()) == mode)
            })
            .filter(|lesson| kind != LessonContextKind::Main || !lesson.applicable_when.is_empty())
            .filter(|lesson| {
                !lesson
                    .not_applicable_when
                    .iter()
                    .any(|condition| lesson_condition_matches(condition, &flat) == Some(true))
            })
            .filter(|lesson| {
                !lesson.applicable_when.is_empty()
                    && lesson
                        .applicable_when
                        .iter()
                        .all(|condition| lesson_condition_matches(condition, &flat) == Some(true))
            })
            .collect();
        lessons.sort_by(|a, b| {
            b.confidence
                .total_cmp(&a.confidence)
                .then(b.updated_at.total_cmp(&a.updated_at))
                .then(a.lesson_id.cmp(&b.lesson_id))
        });
        lessons
    }

    /// 记一次“教训适用却没被采用”的弱负反馈；只累加计数，由校准/整理决定后续处理。
    pub fn note_lesson_unapplied(&mut self, lesson_ids: &[String]) {
        for raw_id in lesson_ids {
            let id = self.canonical_lesson_id(raw_id);
            let Some(lesson) = self.lessons.get(&id) else {
                continue;
            };
            if !matches!(
                lesson.status,
                protocol::LessonStatus::Supported | protocol::LessonStatus::Candidate
            ) || lesson.speculative
            {
                continue;
            }
            let count = self.lesson_unapplied.entry(id).or_insert(0);
            *count = count.saturating_add(1).min(99);
        }
        if self.lesson_unapplied.len() > 32 {
            let mut ordered: Vec<(String, u32)> = self
                .lesson_unapplied
                .iter()
                .map(|(id, count)| (id.clone(), *count))
                .collect();
            ordered.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            ordered.truncate(32);
            self.lesson_unapplied = ordered.into_iter().collect();
        }
    }

    fn decay_lesson_unapplied(&mut self, lesson_id: &str) {
        let Some(remaining) = self
            .lesson_unapplied
            .get(lesson_id)
            .copied()
            .map(|count| count.saturating_sub(1))
        else {
            return;
        };
        if remaining == 0 {
            self.lesson_unapplied.remove(lesson_id);
        } else {
            self.lesson_unapplied
                .insert(lesson_id.to_string(), remaining);
        }
    }

    /// 结构化教训的未应用摘要：只输出达到阈值的弱信号，避免单次无进展误导校准/整理。
    pub fn unapplied_lesson_summary(&self, limit: usize, min_count: u32) -> Vec<Value> {
        let mut rows: Vec<(u32, String, Value)> = self
            .lesson_unapplied
            .iter()
            .filter(|(_, count)| **count >= min_count)
            .filter_map(|(id, count)| {
                let lesson = self.lessons.get(id)?;
                Some((
                    *count,
                    id.clone(),
                    serde_json::json!({
                        "lesson_id": id,
                        "text": lesson.text,
                        "status": lesson.status,
                        "count": count
                    }),
                ))
            })
            .collect();
        rows.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        rows.truncate(limit);
        rows.into_iter().map(|(_, _, row)| row).collect()
    }

    /// 记一条教训只在某个玩法里适用；离开该玩法后不再注入（None 清除作用域表示通用）。
    pub fn note_lesson_mode(&mut self, lesson_id: &str, mode: Option<&str>) {
        match mode {
            Some(mode) if !mode.is_empty() => {
                self.lesson_modes
                    .insert(lesson_id.to_string(), mode.to_string());
            }
            _ => {
                self.lesson_modes.remove(lesson_id);
            }
        }
    }

    pub fn note_lesson_reference(&mut self, lesson_ids: &[String], at: f64) {
        for id in lesson_ids {
            let id = self.canonical_lesson_id(id);
            if let Some(lesson) = self.lessons.get_mut(&id) {
                lesson.usage_stats.referenced = lesson.usage_stats.referenced.saturating_add(1);
                lesson.usage_stats.last_referenced_at = Some(at);
            }
        }
    }

    /// 实际成功提交了相关动作后，把对应教训标记为已执行并移出待办。
    pub fn mark_lessons_for_calls(&mut self, calls: &[ToolCall], now: f64) {
        if calls.is_empty() {
            return;
        }
        for lesson in &mut self.pending_lessons {
            if !lesson.applied && lesson_matches_calls(&lesson.text, calls) {
                lesson.applied = true;
                lesson.applied_at = Some(now);
            }
        }
        self.pending_lessons.retain(|lesson| !lesson.applied);
    }

    /// 把本轮亲眼看见的人记到最后已知位置；看不见的人保留旧记录。
    pub fn note_seen_people(&mut self, world: &kernel::World, observation: &Value, now: f64) {
        let Some(locale) = observation["locale"].as_str() else {
            return;
        };
        let Some(people) = observation["people_here"].as_array() else {
            return;
        };
        for person in people {
            let Some(id) = person["id"].as_str() else {
                continue;
            };
            let Some(actor) = world.actor(id) else {
                continue;
            };
            self.last_seen.insert(
                id.into(),
                LastSeen {
                    name: actor.name.clone(),
                    locale: locale.into(),
                    at: now,
                },
            );
        }
        if self.last_seen.len() > 64 {
            let oldest = self
                .last_seen
                .iter()
                .min_by(|a, b| a.1.at.total_cmp(&b.1.at))
                .map(|(id, _)| id.clone());
            if let Some(id) = oldest {
                self.last_seen.remove(&id);
            }
        }
    }

    /// 更新对一个具体人物的主观判断。目标必须是已有的人；数值越界时夹回合法范围。
    pub fn update_mental_model(&mut self, mut model: MentalModel) {
        if model.target.trim().is_empty() {
            return;
        }
        model.goal_confidence = model.goal_confidence.clamp(0.0, 1.0);
        model.trust = model.trust.clamp(-1.0, 1.0);
        model.hostility = model.hostility.clamp(0.0, 1.0);
        model.deception_risk = model.deception_risk.clamp(0.0, 1.0);
        model.knowledge_guess.retain(|item| !item.trim().is_empty());
        model.evidence.retain(|item| !item.trim().is_empty());
        self.mental_models.insert(model.target.clone(), model);
        while self.mental_models.len() > MENTAL_MODELS_MAX {
            let Some(oldest) = self
                .mental_models
                .iter()
                .min_by(|a, b| a.1.updated_at.total_cmp(&b.1.updated_at))
                .map(|(target, _)| target.clone())
            else {
                break;
            };
            self.mental_models.remove(&oldest);
        }
    }

    /// 动作组结束后推进目标里的结构化步骤：匹配的动作成功记完成，失败记失败，
    /// 依赖它的后续步骤标为跳过。模型仍可用 set_goal 改写计划。
    pub fn advance_plan(&mut self, group: &protocol::ActionGroup, now: f64) -> bool {
        let mut changed = false;
        for goal in self.goals.values_mut().filter(|goal| goal.status.is_open()) {
            if goal.plan_steps.is_empty() {
                continue;
            }
            for result in &group.results {
                let Some((index, step)) =
                    goal.plan_steps.iter_mut().enumerate().find(|(_, step)| {
                        step.status.is_open()
                            && (step.action_id.as_deref() == Some(result.action_id.as_str())
                                || step.verb.as_deref() == Some(result.verb.as_str()))
                    })
                else {
                    continue;
                };
                match result.status {
                    protocol::ActionStatus::Succeeded => {
                        step.status = PlanStepStatus::Done;
                        changed = true;
                    }
                    protocol::ActionStatus::Failed
                    | protocol::ActionStatus::Interrupted
                    | protocol::ActionStatus::Cancelled => {
                        step.status = PlanStepStatus::Failed;
                        let mut failed = BTreeSet::from([index]);
                        loop {
                            let before = failed.len();
                            for (i, step) in goal.plan_steps.iter().enumerate() {
                                if step.status.is_open()
                                    && step.depends_on.is_some_and(|d| failed.contains(&d))
                                {
                                    failed.insert(i);
                                }
                            }
                            if failed.len() == before {
                                break;
                            }
                        }
                        for i in failed {
                            if let Some(step) = goal.plan_steps.get_mut(i) {
                                if step.status.is_open() {
                                    step.status = PlanStepStatus::Skipped;
                                }
                            }
                        }
                        changed = true;
                    }
                }
            }
            if changed {
                goal.updated_at = now;
            }
        }
        changed
    }

    /// 与这些人有关的心智模型；按最近更新排序，最多取 limit 条。
    pub fn mental_models_for(&self, targets: &[String], limit: usize) -> Vec<&MentalModel> {
        let mut models: Vec<_> = self
            .mental_models
            .values()
            .filter(|model| targets.is_empty() || targets.contains(&model.target))
            .collect();
        models.sort_by(|a, b| b.updated_at.total_cmp(&a.updated_at));
        models.truncate(limit);
        models
    }

    /// 记下这一轮当场被退回的工具，下一轮据此判断回复是不是只在改正调用。
    pub(crate) fn remember_retry_tools(&mut self, names: BTreeSet<String>) {
        self.retry_tools = names;
    }
    /// 上一轮某个工具被当场退回、这一轮又调用同一工具：回复文字只是改正调用，不算村民的想法。
    /// 身体动作和互动被世界规则拒绝后重新安排，仍是村民的想法。
    pub(crate) fn is_format_retry(&self, reply: &ModelReply) -> bool {
        reply
            .calls
            .iter()
            .any(|c| self.retry_tools.contains(&c.name))
    }
    /// 已结束目标完整留档；提示词保留所有当前事务和最近几个结束目标。
    pub fn context_goals(&self) -> Vec<&Goal> {
        let mut closed: Vec<_> = self
            .goals
            .values()
            .filter(|g| !g.status.is_open())
            .collect();
        closed.sort_by(|a, b| b.updated_at.total_cmp(&a.updated_at));
        self.goals
            .values()
            .filter(|g| g.status.is_open())
            .chain(closed.into_iter().take(CLOSED_GOALS_IN_CONTEXT))
            .collect()
    }
    /// 接管已有世界时把历史事件全部记为已看过，不当成新中断。
    pub fn start_at_cursor(&mut self, cursor: u64) {
        self.cursors = Cursors {
            acknowledged: cursor,
            delivered: cursor,
            last_notice: cursor,
            folded_through: cursor,
            last_presence: cursor,
        };
    }
    /// 进行中或暂停的目标里提到这个人（名字或编号）。
    pub fn goals_mention(&self, id: &str, name: &str) -> bool {
        self.goals.values().filter(|g| g.status.is_open()).any(|g| {
            [&g.title, &g.commitment, &g.reason]
                .into_iter()
                .chain(&g.next_steps)
                .any(|text| (!name.is_empty() && text.contains(name)) || text.contains(id))
        })
    }
    /// 停止原因；没有停止时为 None。
    pub fn pause_reason(&self) -> Option<&str> {
        self.pause.reason.as_deref()
    }
    /// 停止类别；没有停止时是缺省值，要先看 `pause_reason`。
    pub fn pause_kind(&self) -> PauseKind {
        self.pause.kind
    }
    /// 故障的原因类别；没有停止或不是模型原因时是 Other。
    pub fn pause_cause(&self) -> HoldCause {
        self.pause.cause
    }
    /// 停在等模型上（没有能用的模型）。
    pub fn waiting_for_model(&self) -> bool {
        self.pause.reason.is_some() && self.pause.kind == PauseKind::NoModel
    }
    /// 折叠归档的旧会话（存档目录按折叠编号写成文件）。
    pub fn archives(&self) -> &BTreeMap<u64, Vec<Message>> {
        &self.folded.archives
    }
    /// 从存档目录读回一份折叠归档；同一编号出现两次视为目录损坏。
    pub fn restore_archive(
        &mut self,
        id: u64,
        messages: Vec<Message>,
    ) -> Result<(), crate::AgentError> {
        if self.folded.archives.insert(id, messages).is_some() {
            return Err(crate::AgentError::Restore(format!("对话归档 {id} 重复")));
        }
        Ok(())
    }
    /// 折叠后旧轮次不再是原文，已展示过的目标、索引、主题和观察字段下一轮重新提供。
    /// 自动附带的记忆展示过一次就不再重复：折叠后仍有摘要，需要细节可以 recall。
    pub(crate) fn forget_shown(&mut self) {
        self.folded.known_tokens = None;
        self.shown = Shown {
            shown_memory_ids: std::mem::take(&mut self.shown.shown_memory_ids),
            ..Shown::default()
        };
    }
    pub(crate) fn pause(&mut self, kind: PauseKind, reason: impl Into<String>) {
        self.pause_for(kind, reason, HoldCause::Other);
    }
    pub(crate) fn pause_for(
        &mut self,
        kind: PauseKind,
        reason: impl Into<String>,
        cause: HoldCause,
    ) {
        self.pause = Pause {
            reason: Some(reason.into()),
            kind,
            cause,
        };
    }
    /// 模型能用了：只清掉等模型的停止，连续计数不动。
    pub(crate) fn stop_waiting_for_model(&mut self) -> bool {
        if !self.waiting_for_model() {
            return false;
        }
        self.pause = Pause::default();
        true
    }
    /// 用户主动继续：清除停止原因与类别并重置连续计数；条件仍在时下一次请求前会再次停止。
    pub fn resume(&mut self) -> bool {
        if self.pause.reason.is_none() {
            return false;
        }
        self.pause = Pause::default();
        self.streaks.stale_streak = 0;
        self.streaks.model_failures = 0;
        self.input.rejections = 0;
        self.input.ceiling = None;
        true
    }
    /// 正在等待的条件；没有等待时为 None。
    pub fn sleep(&self) -> Option<&Sleep> {
        self.wake.sleep.as_ref()
    }
    /// 这次唤醒已发出的生活请求数。
    pub fn wake_calls(&self) -> u32 {
        self.wake.wake_calls
    }
    pub(crate) fn postpone(&mut self, sleep: Sleep) {
        self.wake.sleep = Some(sleep);
    }
    /// 本轮观察的处境变了（换地点、换道具、新事件或新提示）：失败计数重新开始。
    pub(crate) fn note_situation(&mut self, digest: u64) {
        if self
            .streaks
            .situation
            .is_some_and(|previous| previous != digest)
        {
            self.streaks.action_failures = 0;
            self.streaks.failures = Default::default();
        }
        self.streaks.situation = Some(digest);
    }
    /// 等待结束或世界变化导致醒来：清掉本次醒来的计数。
    pub(crate) fn wake_up(&mut self) {
        self.wake.sleep = None;
        self.wake.wake_calls = 0;
        self.streaks.no_action = 0;
        self.streaks.action_failures = 0;
        self.streaks.failures = Default::default();
        self.streaks.nudge = None;
        self.streaks.reflection_retries = 0;
    }
    /// 安排被外部改变（接管、交还、世界设定变化）：结束等待、重新计唤醒，精确计数作废。
    pub(crate) fn restart_after_interruption(&mut self) {
        self.wake_up();
        self.forget_known_prefix();
    }
    /// 交谈进行中不再等待；这次唤醒的请求数照旧。
    pub(crate) fn cancel_sleep(&mut self) {
        self.wake.sleep = None;
    }
    /// 这次唤醒又发出一次生活请求。
    pub(crate) fn count_wake_call(&mut self) {
        self.wake.wake_calls += 1;
    }
    /// 待完成工具有了结果，或回复作废：这次唤醒的请求数从零重新计，等待不变。
    pub(crate) fn restart_wake_count(&mut self) {
        self.wake.wake_calls = 0;
    }
    /// 轮到本人发言时唤醒；同一动作版本只唤醒一次。
    pub(crate) fn wake_for_turn(&mut self, revision: u64) {
        if self.wake.last_chat_revision != Some(revision) {
            self.wake.last_chat_revision = Some(revision);
            self.wake_up();
        }
    }
    /// 上一次请求精确计过数的前缀。
    pub fn known_prefix(&self) -> Option<&KnownPrefix> {
        self.folded.known_tokens.as_ref()
    }
    pub(crate) fn remember_known_prefix(&mut self, prefix: KnownPrefix) {
        self.folded.known_tokens = Some(prefix);
    }
    /// 前缀变了或请求上限改了：精确计数作废，下一次按估算。
    pub(crate) fn forget_known_prefix(&mut self) {
        self.folded.known_tokens = None;
    }
    /// 丢弃在途请求：旧回复不再执行，整理批次与精确计数一起作废。
    pub(crate) fn drop_in_flight(&mut self) -> Option<RequestStamp> {
        let stamp = self.in_flight.take()?;
        self.notebook.request = None;
        self.chat.pending = None;
        self.folded.known_tokens = None;
        Some(stamp)
    }
}

fn evidence_ref(outcome_id: &str, at: f64, note: &str) -> protocol::EvidenceRefView {
    protocol::EvidenceRefView {
        event_id: outcome_id.into(),
        tick: at,
        outcome_id: outcome_id.into(),
        note: note.into(),
    }
}

fn push_evidence(list: &mut Vec<protocol::EvidenceRefView>, value: protocol::EvidenceRefView) {
    if list
        .iter()
        .any(|item| item.outcome_id == value.outcome_id && item.note == value.note)
    {
        return;
    }
    if list.len() >= 8 {
        list.remove(0);
    }
    list.push(value);
}

fn is_actionable_lesson(text: &str) -> bool {
    const EMOTION: [&str; 14] = [
        "累", "饿", "渴", "害怕", "担心", "焦虑", "难过", "开心", "高兴", "生气", "紧张", "孤独",
        "疲惫", "安心",
    ];
    const ACTION: [&str; 22] = [
        "去", "先", "再", "别", "不要", "要", "需要", "确认", "带", "问", "看", "查", "找", "避开",
        "离开", "喝", "吃", "休息", "准备", "等", "使用", "告诉",
    ];
    if !EMOTION.iter().any(|word| text.contains(word)) {
        return true;
    }
    ACTION.iter().any(|word| text.contains(word))
}

/// 两条教训是否指同一条规律：短句按原文比，长句用字符二元组的 Jaccard 相似度，
/// 并限制长度比，避免「先确认」这类短句把不相干的长教训合并掉。
/// 教训写给哪一层看：生活主决策只要高置信、带条件的直接经验；行动前自省还能看元教训和候选。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LessonContextKind {
    Main,
    PreReflection,
}

/// 哪条路径在改教训状态：整理统计、生命周期审计，或元学习直接标不稳定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LessonTransitionPath {
    Consolidation,
    Lifecycle,
    MetaDirect,
}

/// 状态迁移的允许规则：Supported 只能靠证据积累，不能由整理/审计一句话升上去。
pub fn lesson_transition_allowed(
    from: protocol::LessonStatus,
    to: protocol::LessonStatus,
    path: LessonTransitionPath,
) -> bool {
    use protocol::LessonStatus::*;
    if from == to {
        return true;
    }
    match path {
        LessonTransitionPath::Consolidation => matches!(
            (from, to),
            (Candidate | Supported, Weakened | Rejected | Retired)
                | (Weakened, Candidate | Rejected | Retired)
                | (Unstable, Candidate | Weakened | Rejected | Retired)
        ),
        LessonTransitionPath::Lifecycle => matches!(
            (from, to),
            (
                Candidate | Supported | Weakened | Unstable,
                Candidate | Weakened | Rejected | Retired | Unstable
            ) | (Retired | Rejected, Candidate)
        ),
        LessonTransitionPath::MetaDirect => {
            matches!(from, Candidate | Supported | Weakened | Unstable) && to == Unstable
        }
    }
}

fn char_bigrams(text: &str) -> BTreeSet<(char, char)> {
    let chars: Vec<char> = text
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_ascii_punctuation())
        .collect();
    chars.windows(2).map(|pair| (pair[0], pair[1])).collect()
}

fn flatten_observation(observation: &Value) -> BTreeMap<String, Value> {
    fn walk(prefix: &str, value: &Value, out: &mut BTreeMap<String, Value>) {
        match value {
            Value::Object(map) => {
                for (key, item) in map {
                    let path = if prefix.is_empty() {
                        key.to_ascii_lowercase()
                    } else {
                        format!("{prefix}.{}", key.to_ascii_lowercase())
                    };
                    walk(&path, item, out);
                }
            }
            Value::Array(items) => {
                for (index, item) in items.iter().enumerate() {
                    walk(&format!("{prefix}.{index}"), item, out);
                }
            }
            other => {
                if !prefix.is_empty() {
                    out.insert(prefix.to_string(), other.clone());
                }
            }
        }
    }
    let mut out = BTreeMap::new();
    walk("", observation, &mut out);
    out
}

/// 教训检索的焦点上下文：本轮涉及的地点、在场的人、眼前道具、事件对象，加上开放目标的地点和标题。
/// 比整段观察原文更聚焦，减少无关字词对相关性打分的干扰。
fn focused_lesson_context(observation: &Value, goals: &BTreeMap<String, Goal>) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut push = |value: &Value, key: &str| {
        if let Some(s) = value[key].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            parts.push(s.to_string());
        }
    };
    push(observation, "locale");
    for person in observation["people_here"].as_array().into_iter().flatten() {
        push(person, "id");
        push(person, "name");
    }
    for prop in observation["visible_props"]
        .as_array()
        .into_iter()
        .flatten()
    {
        push(prop, "id");
        push(prop, "name");
    }
    for event in observation["events"].as_array().into_iter().flatten() {
        for object in event["objects"].as_array().into_iter().flatten() {
            if let Some(s) = object.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                parts.push(s.to_string());
            }
        }
    }
    for goal in goals.values().filter(|g| g.status.is_open()) {
        if let GoalCondition::Action { locale, .. } = &goal.condition {
            parts.push(locale.clone());
        }
        parts.push(goal.title.clone());
    }
    parts.join(" ")
}

fn condition_field_matches(field: &str, path: &str) -> bool {
    let field = field.trim().to_ascii_lowercase().replace(['_', '-'], ".");
    if field.is_empty() {
        return false;
    }
    let path = path.to_ascii_lowercase();
    path == field
        || path.ends_with(&format!(".{field}"))
        || path.ends_with(&format!(".{field}.value"))
        || path.strip_suffix(".value") == Some(field.as_str())
}

/// 用当前观察判断一条教训条件；字段认不出或类型对不上时返回 None（未知，不据此排除）。
fn lesson_condition_matches(
    condition: &protocol::LessonConditionView,
    flat: &BTreeMap<String, Value>,
) -> Option<bool> {
    let observed = flat
        .iter()
        .find(|(path, _)| condition_field_matches(&condition.field, path))
        .map(|(_, value)| value)?;
    let target = &condition.value;
    match condition.operator {
        protocol::ConditionOperator::Equal => Some(values_equal(observed, target)),
        protocol::ConditionOperator::NotEqual => Some(!values_equal(observed, target)),
        protocol::ConditionOperator::Greater => {
            compare_numbers(observed, target).map(|order| order > 0)
        }
        protocol::ConditionOperator::Less => {
            compare_numbers(observed, target).map(|order| order < 0)
        }
        protocol::ConditionOperator::In => target
            .as_array()
            .map(|items| items.iter().any(|item| values_equal(observed, item))),
        protocol::ConditionOperator::NotIn => target
            .as_array()
            .map(|items| !items.iter().any(|item| values_equal(observed, item))),
    }
}

fn values_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x
            .as_f64()
            .zip(y.as_f64())
            .is_some_and(|(x, y)| (x - y).abs() < 1e-6),
        (Value::String(x), Value::String(y)) => x.eq_ignore_ascii_case(y),
        _ => a == b,
    }
}

fn compare_numbers(a: &Value, b: &Value) -> Option<i8> {
    let number = |value: &Value| match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    };
    let (x, y) = (number(a)?, number(b)?);
    Some(if x > y {
        1
    } else if x < y {
        -1
    } else {
        0
    })
}

/// 两段教训文本是不是同一教训，待审队列、教训库与整理候选的去重共用这一把尺子：
/// 先看长度比与双字组合的 Jaccard，再用包含率兜底，让「短引语和它的扩写版」也算重复。
pub(crate) fn lesson_similar(a: &str, b: &str) -> bool {
    let chars = |text: &str| -> Vec<char> {
        text.chars()
            .filter(|c| !c.is_whitespace() && !c.is_ascii_punctuation())
            .collect()
    };
    let (a, b) = (chars(a), chars(b));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a.len() < 6 || b.len() < 6 {
        return a == b;
    }
    let ratio = a.len() as f64 / b.len() as f64;
    // 短引语和它的扩写版长度能差两三倍，只排除相差超过三倍的。
    if !(1.0 / 3.0..=3.0).contains(&ratio) {
        return false;
    }
    let grams = |text: &[char]| -> BTreeSet<(char, char)> {
        text.windows(2).map(|pair| (pair[0], pair[1])).collect()
    };
    let (ga, gb) = (grams(&a), grams(&b));
    let common = ga.intersection(&gb).count();
    if (0.5..=2.0).contains(&ratio) && common * 100 >= ga.union(&gb).count() * 55 {
        return true;
    }
    // 包含率：短侧的双字组合近一半被长侧包住，就算同一教训的一短一长两种写法。
    // 实测真实教训库：重复对包含率约 47%，不同教训最高约 19%，45% 两侧都留有余量。
    let shorter = ga.len().min(gb.len());
    shorter >= 10 && common * 100 >= shorter * 45
}

fn lesson_matches_calls(text: &str, calls: &[ToolCall]) -> bool {
    let ask = ["问", "询问", "聊", "交谈", "开口", "征求"];
    let look = ["看", "查看", "观察", "确认", "打听"];
    let travel = ["去", "前往", "走到", "到达"];
    let give = ["给", "带", "分享", "交给"];
    let body = ["吃", "喝", "服药", "包扎"];
    let goal = ["登记目标", "记下目标", "set_goal"];
    let says = |words: &[&str], markers: &[&str]| {
        words.iter().any(|word| text.contains(word))
            && markers.iter().any(|marker| text.contains(marker))
    };
    for call in calls {
        let args = call.arguments.to_string();
        if (says(&ask, &["问", "询问", "交谈", "聊"])
            && (call.name == "interact"
                || call.name == "offer_invitation"
                || args.contains("交谈")
                || args.contains("询问")))
            || (says(&look, &["查看", "观察", "确认", "打听"])
                && (call.name == "observe"
                    || call.name == "inspect"
                    || args.contains("查看")
                    || args.contains("观察")))
            || (says(&travel, &["前往", "去"])
                && (call.name == "run_actions" && (args.contains("前往") || args.contains("goto"))))
            || (says(&give, &["给", "带", "分享", "交给"])
                && (args.contains("give") || args.contains("分享") || args.contains("转让")))
            || (says(&body, &["吃", "喝", "服药", "包扎"])
                && (args.contains("吃") || args.contains("喝")))
            || (says(&goal, &["目标"]) && call.name == "set_goal")
        {
            return true;
        }
    }
    false
}

fn snapshot_lesson(lesson: &protocol::LessonView) -> protocol::LessonSnapshotView {
    protocol::LessonSnapshotView {
        text: lesson.text.clone(),
        confidence: lesson.confidence,
        status: lesson.status,
        generation: lesson.generation,
        parent_lesson_id: lesson.parent_lesson_id.clone().unwrap_or_default(),
    }
}

fn revision_record(
    revision: &protocol::LessonRevisionView,
    at: f64,
    status: protocol::LessonRevisionStatus,
    before: Option<protocol::LessonSnapshotView>,
    after: Option<protocol::LessonSnapshotView>,
    reason: String,
) -> protocol::LessonRevisionRecordView {
    protocol::LessonRevisionRecordView {
        sim_minutes: at,
        clock: kernel::clock_string(at),
        lesson_id: revision.lesson_id.clone(),
        action: revision.action,
        source: revision.source,
        status,
        before,
        after,
        // 被跳过的修正，跳过原因比模型原本的 rationale 更要紧，一律记原因。
        rationale: if status == protocol::LessonRevisionStatus::Skipped
            || revision.rationale.trim().is_empty()
        {
            reason
        } else {
            revision.rationale.chars().take(160).collect()
        },
        evidence: revision.evidence.clone(),
        // 合并类修正记下实际并入的教训，前端据此显示「并入了《…》」。
        merge_with: revision.merge_with.clone(),
        survival_context: revision.survival_context,
    }
}

fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

fn is_zero_u64(value: &u64) -> bool {
    *value == 0
}

fn is_zero_f64(value: &f64) -> bool {
    *value == 0.0
}

fn push_bounded<T>(list: &mut Vec<T>, value: T, max: usize) {
    if list.len() >= max {
        list.remove(0);
    }
    list.push(value);
}
