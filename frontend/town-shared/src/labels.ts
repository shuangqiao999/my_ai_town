// 协议枚举的展示文案。线上传枚举值，中文只在这里；任何页面都不拿中文做分支条件。
import type {
  AgentState,
  EvidenceSource,
  GatherSkill,
  GoalStatus,
  InteractionStatus,
  LifeStage,
  MemoryKind,
  MemoryStatus,
  NoteStatus,
  OwnedPropSource,
  PauseKind,
  PublicEventKind,
  RequestKind,
  RequestStatus,
  SurvivalDecision,
  SurvivalThreatKind,
  SurvivalThreatSeverity,
  TemplateStatus,
  ToolKind,
} from './protocol'

export const agentStateLabels: Record<AgentState, string> = {
  dead: '已死亡',
  fault: '故障暂停',
  budget: '额度用尽',
  stale: '回复过时',
  rescue: '需要救助',
  chatting: '交谈中',
  interacting: '互动中',
  reflecting: '整理记忆',
  thinking: '思考中',
  acting: '行动中',
  waiting: '等待中',
  undecided: '待决定',
  manual: '附身中',
  unconfigured: '待设置',
  no_model: '等模型',
}

export const pauseKindLabels: Record<PauseKind, string> = {
  fault: '故障暂停',
  budget: '额度用尽',
  stale: '回复过时',
  no_model: '等模型',
}

export const requestKindLabels: Record<RequestKind, string> = {
  life: '生活决策',
  reflection: '记忆整理',
  chat: '交谈发言',
  action_reflection: '行动反思',
  post_action_review: '行动回顾',
  calibration: '人格校准',
  post_action_review_v2: '行动后归因',
  pre_action_reflection_v3: '教训适用性',
  meta_learning_review: '二阶学习',
  consolidation_v2: '结构整理',
  lesson_lifecycle: '教训生命周期',
  autopilot_thought: '自动吃喝心声',
}

export const requestStatusLabels: Record<RequestStatus, string> = {
  in_flight: '进行中',
  adopted: '采纳',
  format_retry: '格式重发',
  outdated: '过时退回',
  failed: '失败',
  dropped: '重启丢弃',
  controlled: '受控操作取消',
}

export const survivalThreatKindLabels: Record<SurvivalThreatKind, string> = {
  injury: '受伤',
  illness: '疾病',
  poison: '中毒',
  cold: '寒冷',
  danger: '危险',
}

export const survivalThreatSeverityLabels: Record<SurvivalThreatSeverity, string> = {
  mild: '轻微',
  moderate: '中等',
  severe: '严重',
}

export const survivalDecisionLabels: Record<SurvivalDecision, string> = {
  defer_survival: '推迟生存',
  handle_survival: '处理生存',
  uncertain: '不确定',
}

export const templateStatusLabels: Record<TemplateStatus, string> = {
  available: '可以请',
  joined: '已住在镇上',
  archived: '已收起',
}

export const goalStatusLabels: Record<GoalStatus, string> = {
  active: '进行中',
  paused: '已暂停',
  completed: '已完成',
  abandoned: '已放弃',
  failed: '失败',
}

export const noteStatusLabels: Record<NoteStatus, string> = {
  candidate: '暂时的判断',
  supported: '有多次经历支持',
  rejected: '已被新证据否定',
}

export const memoryKindLabels: Record<MemoryKind, string> = {
  episode: '经历',
  recognition: '认识',
  experience: '经验',
}

export const gatherSkillLabels: Record<GatherSkill, string> = {
  woodcutting: '伐木',
  foraging: '采集',
  fishing: '捕鱼',
  mining: '采矿',
  farming: '耕作',
}

export const toolKindLabels: Record<ToolKind, string> = {
  axe: '斧',
  pick: '镐',
  knife: '小刀',
  basket: '篮子',
  fishing_rod: '钓竿',
}

export const memorySourceLabels: Record<EvidenceSource, string> = {
  observed: '亲眼看到',
  reported: '听别人说',
  inferred: '自己推测',
  consolidated: '整理提炼',
}

export const memoryStatusLabels: Record<MemoryStatus, string> = {
  active: '记着',
  candidate: '还没确定',
  superseded: '后来改了看法',
}

export const interactionStatusLabels: Record<InteractionStatus, string> = {
  offered: '等待回应',
  running: '进行中',
  succeeded: '完成',
  declined: '已拒绝',
  cancelled: '已取消',
  expired: '已过期',
  interrupted: '已中断',
}

export const ownedPropSourceLabels: Record<OwnedPropSource, string> = {
  claim: '认领',
  gift: '受赠',
  inheritance: '继承',
  purchase: '购买',
  unknown: '未知',
}

export const ownedPropTradeLabels = {
  yes: '可交易',
  no: '不可交易',
}

export const publicEventKindLabels: Record<PublicEventKind, string> = {
  world: '小镇事件',
  culture: '文化事件',
  relationship: '关系事件',
  economy: '经济事件',
}

export const loanStatusLabels = {
  active: '履行中',
  repaid: '已还清',
  defaulted: '已违约',
} as const

export const lifeStageLabels: Record<LifeStage, string> = {
  child: '未成年',
  adult: '成年',
  elder: '老年',
}

export const employmentStatusLabels = {
  active: '生效中',
  ended: '已结束',
} as const

export const relationshipDirectionLabels = {
  up: '上升',
  down: '下降',
  flat: '持平',
}

export const emotionStateLabels = {
  low: '低落',
  calm: '平静',
  good: '愉快',
}

export function labelOrUnknown<T extends string>(map: Record<T, string>, key: T | string): string {
  return (map as Record<string, string>)[key] ?? '未知'
}

export function emotionStateLabel(valence: number): string {
  if (valence <= -10) return emotionStateLabels.low
  if (valence >= 10) return emotionStateLabels.good
  return emotionStateLabels.calm
}
