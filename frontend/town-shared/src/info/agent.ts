import type { ActionReflectionView, ResidentAgentView, ResidentDetailView } from '../protocol'
import { actionMetaFor, localizeActionIds } from '../actionMeta'
import { el as text } from '../dom'
import { clock, playerText } from '../format'
import {
  agentStateLabels,
  gatherSkillLabels,
  goalStatusLabels,
  interactionStatusLabels,
  labelOrUnknown,
  employmentStatusLabels,
  lifeStageLabels,
  loanStatusLabels,
  memoryKindLabels,
  memorySourceLabels,
  memoryStatusLabels,
  ownedPropSourceLabels,
  ownedPropTradeLabels,
  toolKindLabels,
  emotionStateLabel,
  survivalDecisionLabels,
  survivalThreatKindLabels,
  survivalThreatSeverityLabels,
} from '../labels'

type Goal = ResidentDetailView['goals'][number]
type Result = ResidentDetailView['results'][number]
type Interaction = ResidentDetailView['interactions'][number]
type Memory = ResidentDetailView['memories'][number]
type Outcome = NonNullable<ResidentDetailView['outcome_records']>[number]
type Consolidation = NonNullable<ResidentDetailView['consolidation_records']>[number]
type Calibration = NonNullable<ResidentDetailView['calibration_records']>[number]
type Wisdom = NonNullable<ResidentDetailView['wisdom']>
type Lesson = NonNullable<ResidentDetailView['lessons']>[number]
type RevisionRecord = NonNullable<ResidentDetailView['revision_history']>[number]
type UsageRecord = NonNullable<ResidentDetailView['lesson_usage_records']>[number]
type MetaLearning = NonNullable<ResidentDetailView['meta_learning_records']>[number]
type Lifecycle = NonNullable<ResidentDetailView['lifecycle_records']>[number]
type Stagnation = NonNullable<ResidentDetailView['stagnation_reviews']>[number]
type SurvivalThreats = NonNullable<ResidentDetailView['survival_threats']>

const resultStatusLabels = {
  succeeded: '完成',
  failed: '失败',
  interrupted: '中断',
  cancelled: '取消',
}

const alignmentLabels = { high: '高', medium: '中', low: '低' }
const riskLabels = { none: '无', low: '低', medium: '中', high: '高' }
const accuracyLabels = {
  accurate: '预判准确',
  optimistic: '预判乐观',
  pessimistic: '预判悲观',
  unknown: '未知',
}
const progressLabels = {
  advanced: '推进了目标',
  stalled: '原地踏步',
  regressed: '倒退了',
  unknown: '未知',
}
const lessonStatusLabels: Record<string, string> = {
  candidate: '待验证',
  supported: '有支持',
  weakened: '被削弱',
  rejected: '被否定',
  retired: '已退休',
  unstable: '不稳定',
}
const effectLabels: Record<string, string> = {
  helpful: '有用',
  neutral: '一般',
  harmful: '有害',
  unknown: '未知',
}
const attributionLabels: Record<string, string> = {
  none: '没有明确原因',
  action_choice: '动作选择',
  lesson_misapplication: '教训误用',
  information_gap: '信息不足',
  environment_change: '环境变化',
  execution_error: '执行错误',
  survival_neglect: '错过生存窗口',
}
const misapplicationLabels: Record<string, string> = {
  condition_too_broad: '条件太宽',
  condition_missed: '漏看条件',
  context_misread: '看错情境',
  lesson_outdated: '经验过时',
  lesson_overgeneralized: '过度泛化',
}
const applicabilityLabels: Record<string, string> = {
  applicable: '适用',
  low_confidence_applicable: '低置信适用',
  not_applicable: '不适用',
  uncertain: '不确定',
}
const usageLabels: Record<string, string> = {
  direct_guidance: '直接指导',
  constraint: '约束',
  risk_warning: '风险提醒',
  use_with_caution: '谨慎使用',
}
const revisionLabels: Record<string, string> = {
  refine: '细化',
  split: '拆分',
  merge: '合并',
  weaken: '削弱',
  retire: '退休',
  no_change: '暂不改',
}
const revisionSourceLabels: Record<string, string> = {
  meta_learning: '误用诊断',
  consolidation: '整理审核',
  lifecycle: '生命周期',
}
const revisionStatusLabels: Record<string, string> = {
  applied: '已应用',
  skipped: '已跳过',
}
const usageSourceLabels: Record<string, string> = {
  pre: '行动前',
  post: '行动后',
  consolidation: '整理',
}
const misapplicationSourceLabels: Record<string, string> = {
  explicit: '模型显式',
  failure_attribution: '失败归因',
  harmful_effect: '有害结果',
  pre_contradiction: '判断矛盾',
  lifecycle_unstable: '生命周期',
}
const conditionFieldLabels: Record<string, string> = {
  negotiation_type: '谈判类型',
  future_critical_resource: '未来关键资源',
  resource_state: '资源状态',
  partner_influence: '伙伴影响',
  rule_type: '规则类型',
  relationship_history: '关系历史',
  goal_type: '目标类型',
  threat_level: '威胁程度',
  phase: '阶段',
  people_here: '在场的人',
  person_count_visible: '可见人数',
  location: '地点',
  location_elevation: '地点高低',
  location_type: '地点类型',
  food_source: '食物来源',
  remaining_coconuts: '剩余椰子',
  threat_assessment_done: '是否完成威胁判断',
  exploration_progress: '探索进度',
  weapon_status: '武器状态',
  weapon_count: '武器数量',
  recent_outcomes: '最近行动结果',
  goal: '目标',
  info_gap_location: '信息缺口地点',
  judgement_status: '判断状态',
  resource_type: '资源类型',
  resource_amount: '资源数量',
  supply: '补给',
  time_of_day: '时段',
  health: '健康',
  health_state: '健康状态',
  water: '水分',
  fullness: '饱腹',
  energy: '精力',
  inventory: '随身物品',
  body: '身体',
  relationship: '关系',
  relationship_type: '关系类型',
  trust: '信任',
  hostility: '敌意',
  distance: '距离',
  danger: '危险',
  cold: '寒冷',
  illness: '疾病',
  injury: '受伤',
  poison: '中毒',
  weather: '天气',
  exposure: '室内外',
  light: '光线',
  current_need: '当前需求',
  need: '需求',
  role: '角色',
  social: '社交',
  survival: '生存',
  condition: '状态',
  state: '状态',
  status: '状态',
  type: '类型',
  target: '目标',
  value: '数值',
  activity: '活动',
  interaction_type: '互动类型',
  acquaintance_level: '熟识程度',
  familiarity: '熟悉程度',
  topic: '话题',
  time_limit: '时限',
  meeting_time: '约定时间',
  context: '情境',
  action_stage: '行动阶段',
  scene: '场景',
  town_knowledge: '镇上见闻',
  thirst: '口渴',
  hunger: '饥饿',
  water_level: '水分水平',
  record_location_known: '地点是否已知',
}

const calibrationDimensionLabels: Record<string, string> = {
  caution: '谨慎',
  trust_baseline: '信任基线',
  exploration: '探索',
  social_initiative: '社交主动',
  reflection_confidence: '反思把握',
}

const uiTermLabels: [RegExp, string][] = [
  [/\bmild\b/gi, '轻微'],
  [/\bmoderate\b/gi, '中等'],
  [/\bsevere\b/gi, '严重'],
  [/\blow\b/gi, '低'],
  [/\bmedium\b/gi, '中'],
  [/\bhigh\b/gi, '高'],
  [/\bnone\b/gi, '无'],
  [/\bunknown\b/gi, '未知'],
  [/\baccurate\b/gi, '准确'],
  [/\boptimistic\b/gi, '乐观'],
  [/\bpessimistic\b/gi, '悲观'],
  [/\bbright\b/gi, '明亮'],
  [/\bdim\b/gi, '昏暗'],
  [/\bdark\b/gi, '黑暗'],
  [/\bindoor\b/gi, '室内'],
  [/\boutdoor\b/gi, '室外'],
  [/\boffstage\b/gi, '不在场'],
  [/\bdawn\b/gi, '黎明'],
  [/\bdusk\b/gi, '黄昏'],
  [/\bnight\b/gi, '夜晚'],
]

let activeLessonTitles = new Map<string, string>()
let activeLessonMerges = new Map<string, string>()

function setLessonTitles(view: ResidentDetailView) {
  activeLessonTitles = new Map(
    [...(view.lessons ?? []), ...(view.pending_meta_lessons ?? [])].map((lesson) => [
      lesson.lesson_id,
      lesson.text,
    ])
  )
  activeLessonMerges = new Map(Object.entries(view.lesson_merges ?? {}))
}

function canonicalLessonId(id: string): string {
  let current = id
  const seen = new Set<string>()
  while (activeLessonMerges.has(current) && !seen.has(current)) {
    seen.add(current)
    current = activeLessonMerges.get(current) ?? current
  }
  return current
}

function lessonTitle(id: string): string {
  return activeLessonTitles.get(canonicalLessonId(id)) ?? activeLessonTitles.get(id) ?? '一条教训'
}

function localizeLessonRefs(value: string): string {
  let text = value
  for (const [id, title] of activeLessonTitles) {
    text = text.split(`${id}：`).join('')
    text = text.split(`${id}:`).join('')
    text = text.split(id).join(`《${title}》`)
  }
  text = text.replace(/[A-Z][A-Z0-9]*(?:[-_][A-Z0-9]+){1,}[：:]\s*/g, '')
  text = text.replace(/\b[A-Z][A-Z0-9]*(?:[-_][A-Z0-9]+){1,}\b/g, '一条教训')
  return text
}

const cultureNormLabels: Record<string, string> = {
  violence: '尚武/冲突',
  labor: '劳作',
  inheritance: '继承',
  reciprocity: '互惠',
  scheme: '权谋',
  courtship: '求爱/亲密',
  care: '关怀',
  harmony: '和解',
  romance: '情感',
  affection: '关怀',
}

function localizedText(value: string): string {
  let text = localizeActionIds(localizeLessonRefs(value))
  for (const [pattern, label] of uiTermLabels) text = text.replace(pattern, label)
  return playerText(text)
}

const conditionOperatorPrefixes: Record<string, string> = {
  not_equal: '不为',
  greater: '高于',
  less: '低于',
  not_in: '不属于',
}

function conditionValueText(value: unknown): string {
  if (Array.isArray(value)) return value.map(conditionValueText).filter(Boolean).join('、')
  if (value === null || value === undefined || typeof value === 'object') return ''
  return String(value)
}

function conditionLabel(condition: Lesson['applicable_when'][number]): string {
  if (condition.description?.trim()) {
    const description = localizedText(condition.description)
    if (!/[A-Za-z]{3,}/.test(description)) return description
  }
  // 没映射的字段照原样显示字段名：把真实条件摆出来，好过一律盖成「其他情境条件」。
  const field = conditionFieldLabels[condition.field] ?? condition.field
  const values = conditionValueText(condition.value)
  if (!values) return field
  const prefix = conditionOperatorPrefixes[condition.operator]
  return prefix ? `${field}（${prefix} ${values}）` : `${field}（${values}）`
}
const planStepStatusLabels = {
  pending: '待做',
  active: '进行中',
  done: '完成',
  failed: '失败',
  skipped: '跳过',
}
const lightLabels: Record<string, string> = {
  bright: '明亮',
  dim: '昏暗',
  dark: '黑暗',
}
const exposureLabels: Record<string, string> = {
  indoor: '室内',
  outdoor: '室外',
  unknown: '位置不明',
  offstage: '不在场',
}
const socialKindLabels: Record<string, string> = {
  ally: '结盟',
  negotiate: '谈判',
}
const promiseStatusLabels: Record<string, string> = {
  active: '进行中',
  kept: '已履行',
  broken: '已违背',
  expired: '已过期',
}
const motiveLabels: Record<string, string> = {
  survival: '生存',
  resource: '资源',
  goal: '目标',
  relationship: '关系',
  revenge: '报复',
  none: '没有明确动机',
}
const justificationLabels: Record<string, string> = {
  high: '理由充分',
  medium: '理由一般',
  low: '理由较弱',
  none: '没有对象',
}

function outcomeRow(o: Outcome): HTMLElement {
  const row = text('article', '', 'agent-outcome')
  row.append(
    text('strong', `${o.clock} · ${accuracyLabels[o.prediction_accuracy]}`),
    text('p', `「${localizedText(o.summary)}」`),
    text('p', `${progressLabels[o.goal_progress]} · ${localizedText(o.goal_note)}`, 'dim')
  )
  for (const effect of o.unexpected_effects)
    row.append(text('p', `意外：${localizedText(effect)}`, 'dim'))
  if (o.lesson) row.append(text('p', `学到了：${localizedText(o.lesson)}`, 'dim'))
  if (o.failure_attribution && o.failure_attribution.kind !== 'none')
    row.append(
      text(
        'p',
        `归因：${attributionLabels[o.failure_attribution.kind] ?? o.failure_attribution.kind}${o.failure_attribution.explanation ? ` · ${localizedText(o.failure_attribution.explanation)}` : ''}`,
        'dim'
      )
    )
  if (o.failure_attribution?.secondary_kind)
    row.append(
      text(
        'p',
        `次要归因：${attributionLabels[o.failure_attribution.secondary_kind] ?? o.failure_attribution.secondary_kind}${o.failure_attribution.lesson_id ? ` · ${lessonTitle(o.failure_attribution.lesson_id)}` : ''}`,
        'dim'
      )
    )
  for (const effect of o.lesson_effectiveness ?? [])
    row.append(
      text(
        'p',
        `教训《${lessonTitle(effect.lesson_id)}》：${effectLabels[effect.effect] ?? effect.effect}${effect.reason ? ` · ${localizedText(effect.reason)}` : ''}`,
        'dim'
      )
    )
  if (o.misapplication_signal?.is_misapplication)
    row.append(
      text(
        'p',
        `误用《${lessonTitle(o.misapplication_signal.misapplied_lesson_id ?? '')}》${o.misapplication_signal.why_misapplied ? ` · ${misapplicationLabels[o.misapplication_signal.why_misapplied] ?? o.misapplication_signal.why_misapplied}` : ''}${o.misapplication_signal.detail ? ` · ${localizedText(o.misapplication_signal.detail)}` : ''}`,
        'dim'
      )
    )
  if (Number.isFinite(o.confidence_delta) && o.confidence_delta !== 0)
    row.append(
      text(
        'p',
        `信心变化：${o.confidence_delta > 0 ? '+' : ''}${Math.round(o.confidence_delta * 100)}%`,
        'dim'
      )
    )
  return row
}

function consolidationRow(c: Consolidation): HTMLElement {
  const row = text('article', '', 'agent-consolidation')
  row.append(text('strong', c.clock), text('p', `「${localizedText(c.period_summary)}」`))
  for (const lesson of c.lessons) {
    const bits = [`经验：${localizedText(lesson.text)}`]
    if (lesson.evidence) bits.push(`依据：${localizedText(lesson.evidence)}`)
    if (Number.isFinite(lesson.confidence))
      bits.push(`把握 ${Math.round(lesson.confidence * 100)}%`)
    if (lesson.tags.length) bits.push(lesson.tags.join('、'))
    row.append(text('p', bits.join(' · '), 'dim'))
  }
  for (const rel of c.relationship_updates)
    row.append(text('p', `${localizedText(rel.target)}：${localizedText(rel.judgment)}`, 'dim'))
  if (c.self_model.identity_note)
    row.append(text('p', `当次自我认识：${localizedText(c.self_model.identity_note)}`, 'dim'))
  if (c.self_model.strengths.length)
    row.append(text('p', `擅长：${c.self_model.strengths.map(playerText).join('、')}`, 'dim'))
  if (c.self_model.weaknesses.length)
    row.append(text('p', `弱点：${c.self_model.weaknesses.map(playerText).join('、')}`, 'dim'))
  if (c.goal_adjustment)
    row.append(
      text(
        'p',
        `目标调整：${localizedText(c.goal_adjustment.reason) || '需要调整'}${c.goal_adjustment.suggested_long_term_goals.length ? ` · ${c.goal_adjustment.suggested_long_term_goals.map(playerText).join('、')}` : ''}`,
        'dim'
      )
    )
  return row
}

function calibrationRow(c: Calibration): HTMLElement {
  const row = text('article', '', 'agent-calibration')
  row.append(text('strong', c.clock), text('p', `「${localizedText(c.summary)}」`))
  for (const adjustment of c.adjustments ?? [])
    row.append(
      text(
        'p',
        `${calibrationDimensionLabels[adjustment.dimension] ?? adjustment.dimension} ${adjustment.delta > 0 ? '+' : ''}${adjustment.delta.toFixed(2)} · ${localizedText(adjustment.reason)}${adjustment.evidence ? ` · ${localizedText(adjustment.evidence)}` : ''}`,
        'dim'
      )
    )
  if (c.personality_note) row.append(text('p', localizedText(c.personality_note), 'dim'))
  return row
}

/// 智慧摘要：成长记录现算的观察窗口，一行概括「有没有变更聪明」。
function wisdomRow(w: Wisdom): HTMLElement {
  const row = text('article', '', 'agent-wisdom')
  const pct = (value: number) => `${Math.round(value * 100)}%`
  const trend = w.prediction_trend
  const trendText = trend > 0.001 ? `↑${pct(trend)}` : trend < -0.001 ? `↓${pct(-trend)}` : '持平'
  // 分母为 0 时不显示 0%，容易被读成「全不准 / 全不利」，改说暂无评价。
  const predictionText = w.prediction_known_count
    ? `预判准确 ${pct(w.prediction_accuracy)}（${w.prediction_known_count} 次已知 · 趋势${trendText}）`
    : '预判准确 暂无评价'
  const usefulText = w.lesson_evaluated
    ? `有用率 ${pct(w.lesson_useful_rate)}（${w.lesson_evaluated} 次评价）`
    : '有用率 暂无评价'
  row.append(
    text(
      'p',
      `${w.outcome_count} 次回顾 · ${predictionText}${w.goal_known_count ? ` · 目标推进 ${pct(w.goal_advance_rate)}（${w.goal_known_count} 次已知）` : ''}`,
      'dim'
    ),
    text(
      'p',
      `教训 ${w.lesson_active}/${w.lesson_total} 活跃 · ${usefulText} · 引用 ${w.lesson_referenced} 次`,
      'dim'
    ),
    text(
      'p',
      w.calibration_count
        ? `校准 ${w.calibration_count} 次 · 最近漂移 ${w.calibration_recent_drift.toFixed(2)}`
        : '还没有校准',
      'dim'
    )
  )
  return row
}

function lessonRow(lesson: Lesson, merges: Record<string, string> = {}): HTMLElement {
  const row = text('article', '', 'agent-lesson')
  const conditions = lesson.applicable_when.map(conditionLabel)
  const counter = lesson.not_applicable_when.map(conditionLabel)
  const mergedInto = merges[lesson.lesson_id]
  const archived = lesson.status === 'retired' || lesson.status === 'rejected'
  row.append(
    text(
      'strong',
      `${localizedText(lesson.text)} · ${lessonStatusLabels[lesson.status] ?? lesson.status}`
    ),
    text(
      'p',
      `ID ${lesson.lesson_id} · 把握 ${Math.round(lesson.confidence * 100)}% · 引用 ${lesson.usage_stats.referenced} · 有用 ${lesson.usage_stats.helpful} · 不利 ${lesson.usage_stats.harmful}${lesson.usage_stats.evaluated_by ? ` · 评估者 ${lesson.usage_stats.evaluated_by}` : ''}`,
      'dim'
    )
  )
  if (!archived && lesson.parent_lesson_id)
    row.append(text('p', `合并/拆分来源：《${lessonTitle(lesson.parent_lesson_id)}》`, 'dim'))
  if (mergedInto) row.append(text('p', `已并入《${lessonTitle(mergedInto)}》`, 'dim'))
  if (conditions.length)
    row.append(text('p', `适用于：${conditions.map(playerText).join('、')}`, 'dim'))
  if (counter.length)
    row.append(text('p', `不适用于：${counter.map(playerText).join('、')}`, 'dim'))
  if (lesson.speculative) row.append(text('p', '还只是推测', 'dim'))
  if (lesson.origin === 'meta') row.append(text('p', '元教训：关于如何学习和修正经验', 'dim'))
  return row
}

function lessonSection(view: ResidentDetailView, openSections: Set<string>): HTMLElement[] {
  const merges = view.lesson_merges ?? {}
  const lessons = view.lessons ?? []
  const archived = lessons.filter(
    (lesson) => lesson.status === 'retired' || lesson.status === 'rejected'
  )
  const active = lessons.filter(
    (lesson) => lesson.status !== 'retired' && lesson.status !== 'rejected'
  )
  const nodes: HTMLElement[] = [text('h4', '结构化教训')]
  if (!active.length) nodes.push(text('p', '当前没有在册的结构化教训', 'dim'))
  for (const lesson of active) nodes.push(lessonRow(lesson, merges))
  if (archived.length)
    nodes.push(
      fold(
        `已退休 / 已合并（${archived.length} 条）`,
        'lessons-archived',
        archived.map((lesson) => lessonRow(lesson, merges)),
        openSections
      )
    )
  return nodes
}

function revisionRecordRow(record: RevisionRecord): HTMLElement {
  const row = text('article', '', 'agent-revision')
  row.append(
    text(
      'strong',
      `${record.clock} · 《${lessonTitle(record.lesson_id)}》 · ${revisionLabels[record.action] ?? record.action} · ${revisionStatusLabels[record.status] ?? record.status}`
    ),
    text(
      'p',
      `${revisionSourceLabels[record.source] ?? record.source}${record.survival_context ? ' · 生存情境降权' : ''}${record.rationale ? ` · ${localizedText(record.rationale)}` : ''}`,
      'dim'
    )
  )
  // 合并类修正列出实际并入了哪些教训，「已应用」才不像应用了个寂寞。
  if (record.action === 'merge' && record.merge_with?.length)
    row.append(
      text(
        'p',
        `并入了：${record.merge_with
          .map((id) => `《${activeLessonTitles.get(id) ?? '一条教训'}》`)
          .join('、')}`,
        'dim'
      )
    )
  if (record.before || record.after) {
    const before = record.before
      ? `${localizedText(record.before.text)}（${Math.round(record.before.confidence * 100)}%）`
      : '无'
    const after = record.after
      ? `${localizedText(record.after.text)}（${Math.round(record.after.confidence * 100)}%）`
      : '无'
    row.append(text('p', `前：${before} → 后：${after}`, 'dim'))
  }
  return row
}

function usageRecordRow(record: UsageRecord): HTMLElement {
  const bits = [
    record.clock ?? '',
    usageSourceLabels[record.source] ?? record.source,
    lessonTitle(record.lesson_id),
  ].filter(Boolean)
  if (record.verdict) bits.push(applicabilityLabels[record.verdict] ?? record.verdict)
  if (record.usage) bits.push(usageLabels[record.usage] ?? record.usage)
  if (record.effect) bits.push(effectLabels[record.effect] ?? record.effect)
  if (record.note) bits.push(localizedText(record.note))
  return text('p', bits.join(' · '), 'dim')
}

function metaLearningRow(record: MetaLearning): HTMLElement {
  const row = text('article', '', 'agent-meta-learning')
  row.append(
    text(
      'strong',
      `${record.clock} · ${revisionLabels[record.revision.action] ?? record.revision.action}`
    ),
    text('p', `「${localizedText(record.diagnosis)}」`, 'dim'),
    text('p', localizedText(record.detail), 'dim')
  )
  if (record.revision.rationale)
    row.append(text('p', `理由：${localizedText(record.revision.rationale)}`, 'dim'))
  if (record.perception_note)
    row.append(text('p', `观察：${localizedText(record.perception_note)}`, 'dim'))
  if (record.meta_unstable) row.append(text('p', '这次判断还不稳定', 'dim'))
  if (record.meta_lesson)
    row.append(
      text(
        'p',
        `元教训：${localizedText(record.meta_lesson.text)}（${Math.round(record.meta_lesson.confidence * 100)}%）`,
        'dim'
      )
    )
  return row
}

function lifecycleRow(record: Lifecycle): HTMLElement {
  const row = text('article', '', 'agent-lifecycle')
  row.append(
    text('strong', record.clock),
    text('p', `「${localizedText(record.period_summary)}」`, 'dim')
  )
  for (const transition of record.transitions)
    row.append(
      text(
        'p',
        `《${lessonTitle(transition.lesson_id)}》：${lessonStatusLabels[transition.from_status] ?? transition.from_status} → ${lessonStatusLabels[transition.to_status] ?? transition.to_status}${transition.reason ? ` · ${localizedText(transition.reason)}` : ''}`,
        'dim'
      )
    )
  return row
}

function stagnationRow(record: Stagnation): HTMLElement {
  const row = text('article', '', 'agent-stagnation')
  row.append(text('strong', record.clock), text('p', localizedText(record.summary), 'dim'))
  for (const question of record.questions) row.append(text('p', localizedText(question), 'dim'))
  return row
}

function survivalThreatSection(block: SurvivalThreats): HTMLElement[] {
  const nodes: HTMLElement[] = [text('h4', '生存威胁')]
  for (const threat of block.threats) {
    const bits = [
      survivalThreatKindLabels[threat.kind] ?? threat.kind,
      survivalThreatSeverityLabels[threat.severity] ?? threat.severity,
      localizedText(threat.detail),
    ]
    if (threat.approximate) bits.push('近似')
    if (threat.eta_minutes !== undefined) bits.push(`${Math.round(threat.eta_minutes)} 分钟后恶化`)
    if (threat.treatment?.length) bits.push(`建议：${threat.treatment.map(playerText).join('、')}`)
    nodes.push(text('p', bits.join(' · '), `agent-threat ${threat.severity}`))
  }
  if (block.autopilot_active)
    nodes.push(text('p', '当前正在自动处理吃喝，其他威胁将在吃喝完成后处理。', 'dim'))
  return nodes
}

function autopilotThoughtRow(
  thought: NonNullable<ResidentDetailView['autopilot_thoughts']>[number]
): HTMLElement {
  const row = text('article', '', 'agent-autopilot-thought')
  row.append(
    text('strong', thought.clock),
    text('p', `「${localizedText(thought.thought)}」`),
    text('p', thought.action ? `动作：${localizedText(thought.action)}` : '自动处理完成', 'dim')
  )
  return row
}

function reflectionSection(r: ActionReflectionView): HTMLElement[] {
  const rows = [
    text('h4', `刚才的自问 · ${r.clock}`),
    text('p', `「${localizedText(r.internal_thought)}」`),
    text('p', `自问：${localizedText(r.self_question)}`, 'dim'),
    text('p', `预测：${localizedText(r.predicted_outcome)}`, 'dim'),
    text(
      'p',
      `目标对齐：${alignmentLabels[r.goal_alignment]} · 风险：${riskLabels[r.risk]}`,
      'dim'
    ),
  ]
  if (r.motive && r.motive !== 'none')
    rows.push(text('p', `动机：${motiveLabels[r.motive] ?? r.motive}`, 'dim'))
  if (r.target_justification && r.target_justification !== 'none')
    rows.push(
      text(
        'p',
        `目标合理性：${justificationLabels[r.target_justification] ?? r.target_justification}`,
        'dim'
      )
    )
  if (r.risk_note) rows.push(text('p', localizedText(r.risk_note), 'dim'))
  if (r.alternative_considered && r.alternative_considered !== '无')
    rows.push(text('p', `考虑过：${localizedText(r.alternative_considered)}`, 'dim'))
  if (r.expected_cost) rows.push(text('p', `预计代价：${localizedText(r.expected_cost)}`, 'dim'))
  if (typeof r.uncertainty === 'number')
    rows.push(text('p', `不确定性：${Math.round(r.uncertainty * 100)}%`, 'dim'))
  if (r.counterfactual)
    rows.push(text('p', `失败后的路：${localizedText(r.counterfactual)}`, 'dim'))
  if (r.second_best) rows.push(text('p', `第二方案：${localizedText(r.second_best)}`, 'dim'))
  if (typeof r.target_presence_confidence === 'number')
    rows.push(
      text('p', `目标仍在预期地点的把握：${Math.round(r.target_presence_confidence * 100)}%`, 'dim')
    )
  rows.push(text('p', `决定：${localizedText(r.reason)}`, 'dim'))
  if (r.memory_note) rows.push(text('p', `记下的：${localizedText(r.memory_note)}`, 'dim'))
  if (r.evidence_used?.length)
    rows.push(text('p', `依据：${r.evidence_used.map(playerText).join('；')}`, 'dim'))
  if (r.personality_influence)
    rows.push(text('p', `人格影响：${localizedText(r.personality_influence)}`, 'dim'))
  for (const lesson of r.referenced_lessons ?? [])
    rows.push(text('p', `用到教训：${localizedText(lesson.text)}`, 'dim'))
  for (const applicability of r.lesson_applicability ?? [])
    rows.push(
      text(
        'p',
        `适用性《${lessonTitle(applicability.lesson_id)}》：${applicabilityLabels[applicability.verdict] ?? applicability.verdict} · ${Math.round(applicability.confidence * 100)}%${applicability.reason ? ` · ${localizedText(applicability.reason)}` : ''}`,
        'dim'
      )
    )
  for (const plan of r.lesson_usage_plan ?? [])
    rows.push(
      text(
        'p',
        `使用《${lessonTitle(plan.lesson_id)}》：${usageLabels[plan.usage] ?? plan.usage}${plan.how ? ` · ${localizedText(plan.how)}` : ''}`,
        'dim'
      )
    )
  if (r.should_register_goal)
    rows.push(
      text(
        'p',
        `建议登记目标${r.suggested_goal ? `：${localizedText(r.suggested_goal)}` : ''}`,
        'dim'
      )
    )
  const assessment = r.survival_threat_assessment
  if (assessment) {
    rows.push(
      text(
        'p',
        `生存判断：${survivalDecisionLabels[assessment.overall_decision] ?? assessment.overall_decision}${assessment.justification ? ` · ${localizedText(assessment.justification)}` : ''}`,
        'dim'
      )
    )
    for (const threat of assessment.threats_seen)
      rows.push(
        text(
          'p',
          `${survivalThreatKindLabels[threat.kind] ?? threat.kind} · ${survivalThreatSeverityLabels[threat.severity] ?? threat.severity} · ${threat.handled ? '已处理' : '未处理'}${threat.reason ? ` · ${localizedText(threat.reason)}` : ''}`,
          'dim'
        )
      )
  }
  return rows
}

/** 状态和原因；调用次数、token 这些在「消耗」页里 */
function header(view: ResidentAgentView): HTMLElement[] {
  return [
    text('strong', agentStateLabels[view.state]),
    text('p', localizedText(view.reason), 'dim'),
    text('p', 'AI 用了多少、花了多少，在「消耗」里看', 'agent-meter'),
  ]
}

/** 小标题 + 空提示 + 每项一行 */
function section<T>(title: string, items: T[], empty: string, row: (item: T) => HTMLElement) {
  const nodes: HTMLElement[] = [text('h4', title)]
  if (!items.length) nodes.push(text('p', empty, 'dim'))
  for (const item of items) nodes.push(row(item))
  return nodes
}

type OwnedProp = NonNullable<ResidentDetailView['owned_props']>[number]
type CultureStory = NonNullable<NonNullable<ResidentDetailView['culture']>['stories']>[number]

function fold(
  title: string,
  key: string,
  body: Node[],
  openSections: Set<string>
): HTMLDetailsElement {
  const details = document.createElement('details')
  details.className = 'agent-fold'
  details.open = openSections.has(key)
  details.append(text('summary', title), ...body)
  details.addEventListener('toggle', () => {
    if (details.open) openSections.add(key)
    else openSections.delete(key)
  })
  return details
}

function deltaText(value: number): string {
  if (Math.abs(value) < 0.05) return ''
  return `${value > 0 ? '↑' : '↓'} ${value > 0 ? '+' : ''}${value.toFixed(1)}`
}

function assetRow(prop: OwnedProp): HTMLElement {
  const row = text('div', '', 'agent-asset')
  const name = text('strong', prop.name, 'agent-asset-name')
  name.title = prop.name
  row.append(
    name,
    text('span', ` ×${prop.quantity}`, 'agent-asset-meta'),
    text(
      'span',
      ` · ${labelOrUnknown(ownedPropSourceLabels, prop.source)} · ${
        prop.tradable ? ownedPropTradeLabels.yes : ownedPropTradeLabels.no
      } · ${prop.locale}`,
      'agent-asset-meta'
    )
  )
  return row
}

function assetSection(props: OwnedProp[], openSections: Set<string>): HTMLElement {
  const body: Node[] = []
  if (!props.length) body.push(text('p', '暂无持有资产', 'dim'))
  else {
    const visible = props.slice(0, 5)
    body.push(...visible.map(assetRow))
    if (props.length > 5) {
      const rest = text('div')
      rest.hidden = true
      rest.append(...props.slice(5).map(assetRow))
      const more = text('button', `展开全部（${props.length - 5}）`, 'agent-more')
      more.type = 'button'
      more.addEventListener('click', () => {
        rest.hidden = !rest.hidden
        more.textContent = rest.hidden ? `展开全部（${props.length - 5}）` : '收起'
      })
      body.push(rest, more)
    }
  }
  return fold(`持有资产（${props.length}）`, 'assets', body, openSections)
}

function storyRow(story: CultureStory): HTMLElement {
  const row = text('div', '', 'agent-story')
  const body = text('p', story.text, 'agent-story-text')
  row.append(
    text(
      'p',
      `${clock(story.at)}${story.actors?.length ? ` · ${story.actors.join('、')}` : ''}`,
      'agent-story-meta'
    ),
    body
  )
  if (story.text.length > 72) {
    body.classList.add('clamp')
    const more = text('button', '展开', 'agent-more')
    more.type = 'button'
    more.addEventListener('click', () => {
      body.classList.toggle('clamp')
      more.textContent = body.classList.contains('clamp') ? '展开' : '收起'
    })
    row.append(more)
  }
  return row
}

function cultureStories(stories: CultureStory[] | undefined): HTMLElement[] {
  const nodes: HTMLElement[] = [text('h4', '小镇故事')]
  if (!stories?.length) nodes.push(text('p', '还没有故事', 'dim'))
  else nodes.push(...stories.slice(0, 5).map(storyRow))
  return nodes
}

function goalRow(goal: Goal) {
  const row = text('article', '', 'agent-goal')
  row.dataset.goalId = goal.id
  row.append(text('strong', `${goal.title} · ${goalStatusLabels[goal.status]}`))
  const ongoing = goal.status === 'active' || goal.status === 'paused'
  if (goal.commitment)
    row.append(
      text('p', `${ongoing ? '记着的事' : '当时的约定'}：${localizedText(goal.commitment)}`)
    )
  if (goal.reason) row.append(text('p', localizedText(goal.reason), 'dim'))
  if (ongoing && goal.next_steps.length)
    row.append(text('p', `接下来：${localizedText(goal.next_steps.join('、'))}`))
  if (goal.plan_steps?.length) {
    const list = text('div', '', 'agent-plan-steps')
    for (const [index, step] of goal.plan_steps.entries()) {
      const bits = [
        `步骤 ${index + 1}：${localizedText(step.title)}`,
        planStepStatusLabels[step.status] ?? step.status,
      ]
      if (step.depends_on !== undefined) bits.push(`依赖第 ${step.depends_on + 1} 步`)
      if (step.locale) bits.push(step.locale)
      if (step.minutes !== undefined) bits.push(`${Math.round(step.minutes)} 分钟`)
      list.append(text('p', bits.join(' · '), step.status === 'failed' ? 'agent-warn' : 'dim'))
      if (step.fallback) list.append(text('p', `失败后：${localizedText(step.fallback)}`, 'dim'))
    }
    row.append(list)
  }
  return row
}

function resultRow(result: Result) {
  const row = text('article', '', 'agent-result')
  const meta = actionMetaFor(result.action_id, result.verb)
  row.append(
    text('strong', `${meta.icon} ${meta.label} · ${resultStatusLabels[result.status]}`),
    text(
      'p',
      `${meta.categoryLabel} · ${clock(result.ended_at)} · ${localizedText(result.changes.join('、')) || '没有新的世界变化'}`,
      'dim'
    )
  )
  if (result.reason) row.append(text('p', localizedText(result.reason)))
  return row
}

function interactionRow(interaction: Interaction) {
  const row = text('article', '', 'agent-result')
  row.dataset.interactionId = interaction.id
  row.append(
    text('strong', `${interaction.title} · ${interactionStatusLabels[interaction.status]}`),
    text('p', interaction.participants.join('、')),
    text('p', localizedText(interaction.result), 'dim')
  )
  return row
}

/** 记忆一行；来源放在 details 里，opened 是上一次渲染时已展开的记忆 id */
function memoryRow(memory: Memory, opened: Set<string | undefined>) {
  const row = text('article', '', 'agent-memory')
  row.append(
    // 经历最常见，不写；记得好好的也不写，只写来源和改过看法的
    text(
      'p',
      [
        memory.kind === 'episode' ? '' : memoryKindLabels[memory.kind],
        memorySourceLabels[memory.source],
        memory.status === 'active' ? '' : memoryStatusLabels[memory.status],
      ]
        .filter(Boolean)
        .join(' · '),
      'agent-memory-meta'
    ),
    text('p', localizedText(memory.text))
  )
  const details = document.createElement('details')
  details.dataset.memoryId = String(memory.memory_id)
  details.open = opened.has(details.dataset.memoryId)
  details.append(text('summary', `查看来源 · ${clock(memory.at)}`))
  if (memory.replaces.length)
    details.append(text('p', `修正了之前的 ${memory.replaces.length} 条记忆`))
  for (const event of memory.events)
    details.append(text('p', `${clock(event.at)}\n${localizedText(event.text)}`, 'agent-source'))
  row.append(details)
  return row
}

/**
 * 只读投影，分两截：状态和原因跟着名册每拍来（render）；目标、动作结果、互动和记着的事是世界单独发来的
 * 细节（detail），变了才来一份，更新时保留已展开的来源。recorded：重演录像，没有世界可问，细节不显示。
 */
export function createAgentView(box: HTMLElement, recorded = false) {
  box.classList.add('resident-agent')
  const head = text('div')
  const lists = text('div')
  const openSections = new Set<string>()
  /** 上次画的状态和原因；空串是还没画过这个人 */
  let drawn = ''
  function clear() {
    drawn = ''
    lists.replaceChildren()
    box.replaceChildren(text('p', '该村民没有 Agent 会话', 'dim'))
  }
  function render(view?: ResidentAgentView) {
    if (!view) {
      if (drawn) clear()
      return
    }
    const key = `${view.state}\n${view.reason}`
    if (key === drawn) return
    if (!drawn) {
      box.replaceChildren(head, lists)
      // 重演时只有名册：说清这一截为什么空着
      if (recorded) lists.replaceChildren(text('p', '重演录像时不显示目标与记忆', 'dim'))
    }
    drawn = key
    head.replaceChildren(...header(view))
  }
  /** 选中这位的细节到了；null 是世界说他没有（没有 Agent 会话） */
  function detail(view: ResidentDetailView | null) {
    if (!view) return lists.replaceChildren()
    setLessonTitles(view)
    const opened = new Set(
      Array.from(lists.querySelectorAll<HTMLDetailsElement>('details[open]')).map(
        (d) => d.dataset.memoryId
      )
    )
    const fragment = document.createDocumentFragment()
    if (view.survival_threats) fragment.append(...survivalThreatSection(view.survival_threats))
    if (view.reflection) fragment.append(...reflectionSection(view.reflection))
    if (view.autopilot_thoughts?.length)
      fragment.append(
        ...section(
          '自动吃喝心声',
          view.autopilot_thoughts.slice(-5).reverse(),
          '还没有自动吃喝记录',
          autopilotThoughtRow
        )
      )
    if (view.personality) {
      const p = view.personality
      fragment.append(
        text('h4', '人格倾向'),
        text(
          'p',
          `谨慎 ${p.caution.toFixed(2)} · 信任 ${p.trust_baseline.toFixed(2)} · 探索 ${p.exploration.toFixed(2)} · 社交 ${p.social_initiative.toFixed(2)} · 反思 ${p.reflection_confidence.toFixed(2)}`,
          'dim'
        )
      )
    }
    if (view.self_model) {
      const model = view.self_model
      if (model.identity_note)
        fragment.append(text('h4', '自我认识'), text('p', localizedText(model.identity_note)))
      if (model.strengths.length)
        fragment.append(text('p', `擅长：${model.strengths.map(playerText).join('、')}`, 'dim'))
      if (model.weaknesses.length)
        fragment.append(text('p', `弱点：${model.weaknesses.map(playerText).join('、')}`, 'dim'))
    }
    if (view.pending_goal_adjustment) {
      const adjustment = view.pending_goal_adjustment
      fragment.append(
        text('h4', '待调整的目标'),
        text('p', localizedText(adjustment.reason) || '整理后认为需要调整长期目标', 'dim')
      )
      if (adjustment.suggested_long_term_goals.length)
        fragment.append(
          text(
            'p',
            `建议：${adjustment.suggested_long_term_goals.map(playerText).join('、')}`,
            'dim'
          )
        )
    }
    if (view.states?.length)
      fragment.append(
        text('h4', '当前状态'),
        ...view.states.map((state) => {
          const bits = [state.label, state.source]
          if (state.target_name) bits.push(`对 ${state.target_name}`)
          if (state.remaining_minutes !== undefined)
            bits.push(`剩余 ${Math.round(state.remaining_minutes)} 分钟`)
          if (state.blocks_action) bits.push('无法行动')
          bits.push(`可见性 ${state.visibility}`)
          return text('p', bits.join(' · '), state.blocks_action ? 'agent-warn' : 'dim')
        })
      )
    if (view.perception)
      fragment.append(
        text('h4', '此刻视线'),
        text(
          'p',
          `${lightLabels[view.perception.light] ?? view.perception.light} · ${exposureLabels[view.perception.exposure] ?? view.perception.exposure}`,
          'dim'
        )
      )
    if (view.mental_models?.length)
      fragment.append(
        text('h4', '对别人的判断'),
        ...view.mental_models.map((model) => {
          const bits = [
            `${model.name}：${localizedText(model.goal_guess) || '还看不清目标'}`,
            `把握 ${Math.round(model.goal_confidence * 100)}%`,
            `信任 ${model.trust.toFixed(2)}`,
            `敌意 ${Math.round(model.hostility * 100)}%`,
            `欺骗风险 ${Math.round(model.deception_risk * 100)}%`,
          ]
          if (model.knowledge_guess.length)
            bits.push(`可能知道：${model.knowledge_guess.map(playerText).join('、')}`)
          if (model.evidence.length) bits.push(`依据：${model.evidence.map(playerText).join('；')}`)
          return text('p', bits.join(' · '), 'dim')
        })
      )
    if (view.social_offers?.length)
      fragment.append(
        text('h4', '待回应的约定'),
        ...view.social_offers.map((offer) =>
          text(
            'p',
            `${offer.from_name} 提出${socialKindLabels[offer.kind] ?? offer.kind}：${localizedText(offer.terms) || '没有写条件'} · ${Math.round(offer.expires_minutes)} 分钟后失效`,
            'dim'
          )
        )
      )
    if (view.alliances?.length)
      fragment.append(
        text('h4', '联盟'),
        ...view.alliances.map((alliance) =>
          text(
            'p',
            `${alliance.members.map((member) => member.name).join('、')}${alliance.terms ? ` · ${localizedText(alliance.terms)}` : ''}`,
            'dim'
          )
        )
      )
    if (view.promises?.length)
      fragment.append(
        text('h4', '承诺'),
        ...view.promises.map((promise) =>
          text(
            'p',
            `${promise.from_name} → ${promise.to_name}：${localizedText(promise.content)} · ${promiseStatusLabels[promise.status] ?? promise.status}${promise.due_clock ? ` · 到期 ${promise.due_clock}` : ''}`,
            'dim'
          )
        )
      )
    if (view.environment) {
      const environment = view.environment
      if (environment.traps?.length)
        fragment.append(
          text('h4', '陷阱'),
          ...environment.traps.map((trap) =>
            text(
              'p',
              `${trap.locale} · ${localizedText(trap.kind)} · ${trap.owner_name}布置 · ${Math.round(trap.expires_minutes)} 分钟后失效`,
              'dim'
            )
          )
        )
      if (environment.fires?.length)
        fragment.append(
          text('h4', '火'),
          ...environment.fires.map((fire) =>
            text(
              'p',
              `${fire.locale} · 强度 ${fire.intensity.toFixed(1)} · ${fire.owner_name}点燃 · ${Math.round(fire.expires_minutes)} 分钟后熄灭`,
              'dim'
            )
          )
        )
      if (environment.barricades?.length)
        fragment.append(
          text('h4', '封堵'),
          ...environment.barricades.map((barricade) =>
            text(
              'p',
              `${barricade.locale} · ${barricade.owner_name}封住 · ${Math.round(barricade.expires_minutes)} 分钟后失效`,
              'dim'
            )
          )
        )
      if (environment.broken_props?.length)
        fragment.append(
          text('h4', '损坏的道具'),
          ...environment.broken_props.map((prop) => text('p', prop.name, 'dim'))
        )
      if (environment.marks?.length)
        fragment.append(
          text('h4', '记号'),
          ...environment.marks.map((mark) =>
            text(
              'p',
              `${mark.locale} · ${localizedText(mark.symbol)} · ${mark.owner_name}留下`,
              'dim'
            )
          )
        )
    }
    if (view.life)
      fragment.append(
        text(
          'p',
          `年龄 · ${Math.floor(view.life.age_days / 365)} 岁 · ${lifeStageLabels[view.life.stage]}`,
          'dim'
        )
      )
    if (view.employments?.length)
      fragment.append(
        text('h4', '雇佣契约'),
        ...view.employments.map((job) =>
          text(
            'p',
            `${job.employer} → ${job.employee} · 日薪 ${job.wage} · 到期 D${job.until_day} · ${labelOrUnknown(employmentStatusLabels, job.status)}`,
            'dim'
          )
        )
      )
    if (view.leases?.length)
      fragment.append(
        text('h4', '租约'),
        ...view.leases.map((lease) =>
          text(
            'p',
            `${lease.owner} → ${lease.user} · ${lease.prop} · 租金 ${lease.fee} · 到期 D${lease.until_day} · ${labelOrUnknown(employmentStatusLabels, lease.status)}`,
            'dim'
          )
        )
      )
    if (view.skills?.length)
      fragment.append(
        text('h4', '采集技能'),
        ...view.skills.map((s) =>
          text('p', `${gatherSkillLabels[s.skill]} ${s.level} 级（${s.xp} 经验）`, 'dim')
        )
      )
    if (view.tools?.length)
      fragment.append(
        text('h4', '随身工具'),
        ...view.tools.map((t) =>
          text(
            'p',
            `${t.name} · ${toolKindLabels[t.kind]} · 耐久 ${t.durability}/${t.max_durability}`,
            'dim'
          )
        )
      )
    if (view.resource_nodes?.length)
      fragment.append(
        text('h4', '附近资源'),
        ...view.resource_nodes.map((node) =>
          text(
            'p',
            `${node.name} · 余量 ${node.remaining}/${node.capacity}${node.tool ? ` · 工具 ${toolKindLabels[node.tool]}` : ''}${node.owner ? ` · 归 ${node.owner}` : ''}`,
            'dim'
          )
        )
      )
    if (view.relationships?.length)
      fragment.append(
        text('h4', '关系'),
        ...view.relationships.map((rel) => {
          const delta = rel.delta
          const changed = delta
            ? [deltaText(delta.affinity), deltaText(delta.trust), deltaText(delta.fear)]
                .filter(Boolean)
                .join(' ')
            : ''
          return text(
            'p',
            `${rel.name} · 好感 ${rel.affinity.toFixed(0)} · 信任 ${rel.trust.toFixed(0)} · 畏惧 ${rel.fear.toFixed(0)}${changed ? ` · ${changed}` : ''}`,
            'dim'
          )
        })
      )
    if (view.emotions) {
      const e = view.emotions
      const delta = e.delta
        ? [deltaText(e.delta.valence), deltaText(e.delta.stress), deltaText(e.delta.grief)]
            .filter(Boolean)
            .join(' ')
        : ''
      fragment.append(
        text(
          'p',
          `情绪 · ${emotionStateLabel(e.valence)} · 心情 ${e.valence.toFixed(0)} · 压力 ${e.stress.toFixed(0)} · 悲伤 ${e.grief.toFixed(0)}${delta ? ` · ${delta}` : ''}`,
          'dim'
        )
      )
      if (e.reason)
        fragment.append(
          text('p', `最近：${localizedText(e.reason)}${e.at ? ` · ${clock(e.at)}` : ''}`, 'dim')
        )
    }
    if (view.conflicts?.length)
      fragment.append(
        text('h4', '过节'),
        ...view.conflicts.map((conflict) =>
          text(
            'p',
            `${conflict.name} · ${conflict.cause} · 怨气 ${conflict.severity.toFixed(0)}`,
            'dim'
          )
        )
      )
    if (view.culture) {
      if (view.culture.norms.length)
        fragment.append(
          text('h4', '小镇风气'),
          ...view.culture.norms.map((norm) =>
            text(
              'p',
              `${cultureNormLabels[norm.name] ?? norm.name} · ${norm.weight.toFixed(0)}`,
              'dim'
            )
          )
        )
      fragment.append(...cultureStories(view.culture.stories))
    }
    if (view.wallet)
      fragment.append(
        text(
          'p',
          `钱包 · ${view.wallet.balance} ${view.wallet.currency} · 债务 ${view.wallet.debt} · 额度 ${view.wallet.credit_limit}`,
          'dim'
        )
      )
    if (view.bank)
      fragment.append(
        text(
          'p',
          `银行 · 存款 ${view.bank.deposits} · 欠款 ${view.bank.debt} · 信用 ${view.bank.credit_score} · 额度 ${view.bank.credit_limit}`,
          'dim'
        )
      )
    if (view.loans?.length)
      fragment.append(
        text('h4', '贷款契约'),
        ...view.loans.map((loan) =>
          text(
            'p',
            `${loan.id} · 未还 ${loan.outstanding}/${loan.principal} · 到期 D${loan.due_day} · ${labelOrUnknown(loanStatusLabels, loan.status)}`,
            'dim'
          )
        )
      )
    if (view.owned_props || view.wallet)
      fragment.append(assetSection(view.owned_props ?? [], openSections))
    fragment.append(
      ...lessonSection(view, openSections),
      ...section('待审核修正', view.pending_revisions ?? [], '没有待审核的教训修正', (revision) =>
        text(
          'p',
          `《${lessonTitle(revision.lesson_id)}》 · ${revisionLabels[revision.action] ?? revision.action}${revision.survival_context ? ' · 生存情境降权' : ''} · ${localizedText(revision.rationale)}`,
          'dim'
        )
      ),
      ...section(
        '修正历史',
        view.revision_history ?? [],
        '还没有已应用的教训修正',
        revisionRecordRow
      ),
      ...section('教训使用', view.lesson_usage_records ?? [], '还没有教训引用记录', usageRecordRow),
      ...section('待审核元教训', view.pending_meta_lessons ?? [], '没有待审核的元教训', lessonRow),
      ...section(
        '二阶学习',
        view.meta_learning_records ?? [],
        '还没有二阶学习记录',
        metaLearningRow
      ),
      ...section('教训生命周期', view.lifecycle_records ?? [], '还没有生命周期审计', lifecycleRow),
      ...section('停滞复盘', view.stagnation_reviews ?? [], '还没有停滞复盘', stagnationRow),
      ...(view.wisdom ? [text('h4', '智慧摘要'), wisdomRow(view.wisdom)] : []),
      ...section('最近回顾', view.outcome_records ?? [], '还没有行动回顾', outcomeRow),
      ...section('最近整理', view.consolidation_records ?? [], '还没有周期整理', consolidationRow),
      ...section('最近校准', view.calibration_records ?? [], '还没有人格校准', calibrationRow),
      ...section('持续目标', view.goals, '还没有记录目标', goalRow),
      ...section('最近动作结果', view.results, '还没有动作结果', resultRow)
    )
    if (view.interactions.length)
      fragment.append(text('h4', '互动与聊天'), ...view.interactions.map(interactionRow))
    fragment.append(
      ...section('记着的事', view.memories, '还没有记下什么', (memory) => memoryRow(memory, opened))
    )
    lists.replaceChildren(fragment)
  }
  clear()
  return { render, detail, clear, reset: clear }
}
