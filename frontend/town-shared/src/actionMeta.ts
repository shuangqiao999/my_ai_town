// 人类活动动作的中文名、分类、图标与说明：后端返回中文 verb 时也用它统一界面展示。
export type ActionCategory =
  | 'conflict'
  | 'insult'
  | 'property'
  | 'scheme'
  | 'romance'
  | 'care'
  | 'repair'
  | 'social'
  | 'move'
  | 'observe'
  | 'body'
  | 'environment'
  | 'other'

export interface ActionMeta {
  label: string
  category: ActionCategory
  categoryLabel: string
  icon: string
  description: string
}

const CATEGORY_LABELS: Record<ActionCategory, string> = {
  conflict: '争斗',
  insult: '言语冲突',
  property: '财物',
  scheme: '权谋',
  romance: '爱情',
  care: '关怀',
  repair: '修复',
  social: '社交',
  move: '移动',
  observe: '查看',
  body: '身体',
  environment: '环境',
  other: '动作',
}

const CATEGORY_ICONS: Record<ActionCategory, string> = {
  conflict: '\u2694\uFE0E',
  insult: '\u2757',
  property: '\u25C6',
  scheme: '\u2726',
  romance: '\u2665\uFE0E',
  care: '\u2661',
  repair: '\u21BB',
  social: '\u2709',
  move: '\u279C',
  observe: '\u25CE',
  body: '\u2695',
  environment: '\u2692\uFE0E',
  other: '\u2726',
}

function meta(label: string, category: ActionCategory, description: string): ActionMeta {
  return {
    label,
    category,
    categoryLabel: CATEGORY_LABELS[category],
    icon: CATEGORY_ICONS[category],
    description,
  }
}

export const ACTION_META: Record<string, ActionMeta> = {
  // 争斗与言语冲突
  push: meta('推搡', 'conflict', '推对方一把，打断动作并造成轻伤'),
  strike: meta('殴打', 'conflict', '用轻重不同的力度攻击对方'),
  threaten: meta('威胁', 'conflict', '以优势逼迫对方服从'),
  provoke: meta('挑衅', 'conflict', '用言语或姿态故意刺激对方'),
  challenge: meta('挑战', 'conflict', '向对方公开叫阵或要求较量'),
  extort: meta('勒索', 'conflict', '以威胁逼迫对方交出财物或承诺'),
  insult: meta('辱骂', 'insult', '当面用言语羞辱或激怒对方'),
  feint: meta('假动作', 'conflict', '用假动作诱使对方露出破绽'),
  // 财物
  snatch: meta('抢夺', 'property', '趁对方不备夺走物品'),
  rob: meta('抢', 'property', '当面夺走对方物品'),
  steal: meta('偷', 'property', '趁对方睡着或倒下拿走物品'),
  loot: meta('搜身', 'property', '拿走死者身上的物品'),
  // 权谋
  deceive: meta('迷惑', 'scheme', '用话术让对方误判形势'),
  manipulate: meta('挑拨', 'scheme', '暗中挑拨两人关系'),
  spread_rumor: meta('散播谣言', 'scheme', '散布关于某人的说法'),
  betray: meta('背叛', 'scheme', '背弃盟友以获取利益'),
  bribe: meta('贿赂', 'scheme', '用物品换取对方帮忙'),
  negotiate: meta('谈判', 'social', '与对方协商条件'),
  ally: meta('结盟', 'social', '与对方约定共同目标和分工'),
  promise: meta('承诺', 'social', '应承对方一件会被追踪的事'),
  // 爱情、关怀与修复
  confess_love: meta('表白', 'romance', '向对方表达爱意或深切好感'),
  embrace: meta('拥抱', 'romance', '给对方一个拥抱或亲密接触'),
  comfort: meta('安慰', 'care', '陪伴并安抚情绪低落的对方'),
  apologize: meta('道歉', 'repair', '向对方承认错误或表达歉意'),
  reconcile: meta('和解', 'repair', '与有过冲突的人放下旧怨'),
  befriend: meta('结交', 'social', '主动向对方示好，建立友谊'),
  share: meta('分享', 'social', '把物品或情报分享给别人'),
  cover: meta('掩护', 'care', '替同伴挡住威胁'),
  rescue: meta('救助', 'care', '救助受伤或倒地的人'),
  call_for_help: meta('求助', 'care', '向在场的人说明需要帮助'),
  // 基础动作
  goto: meta('前往', 'move', '移动到已知地点'),
  stay: meta('停留', 'move', '在原地停留一段时间'),
  sprint: meta('快跑', 'move', '用更快速度离开或追逐'),
  hide: meta('躲藏', 'move', '藏进当前地点的遮蔽处'),
  look: meta('查看四周', 'observe', '查看周围环境'),
  search: meta('搜寻', 'observe', '翻找藏着的东西'),
  inspect: meta('查看', 'observe', '仔细查看物品或人'),
  observe: meta('观察', 'observe', '观察当前状态'),
  probe: meta('试探', 'scheme', '用话语试探对方意图'),
  eavesdrop: meta('监听', 'observe', '偷听附近的交谈'),
  peek: meta('偷看', 'observe', '查看对方随身物品和动作'),
  scout: meta('探路', 'observe', '查看附近地点'),
  tail: meta('尾随', 'observe', '跟踪对方'),
  pick_up: meta('拾取', 'property', '把物品拿进背包'),
  drop: meta('放下', 'property', '把随身物品放到当前地点'),
  store: meta('存放', 'property', '把物品放进容器'),
  retrieve: meta('取回', 'property', '从容器取回物品'),
  take: meta('领取', 'property', '从公共来源领取物品'),
  bandage: meta('包扎', 'body', '处理自己或他人的伤口'),
  take_medicine: meta('服药', 'body', '服用药物'),
  play_dead: meta('装死', 'body', '倒地假装已经死亡'),
  hold_breath: meta('屏息', 'body', '水下或浓烟中延长安全时间'),
  set_trap: meta('设置陷阱', 'environment', '在暗处布置陷阱'),
  sabotage: meta('破坏', 'environment', '让设施或物品失效'),
  barricade: meta('封锁', 'environment', '用材料封住通道'),
  ignite: meta('点火', 'environment', '点燃可燃物'),
  mark: meta('做记号', 'environment', '留下记号'),
  stash: meta('藏匿物品', 'environment', '把物品藏在只有自己知道的位置'),
}

const BY_LABEL = new Map<string, ActionMeta>(
  Object.values(ACTION_META).map((item) => [item.label, item])
)

const VERB_ALIASES: Record<string, string> = {
  抢: 'rob',
  偷: 'steal',
  搜身: 'loot',
  推搡: 'push',
  殴打: 'strike',
  威胁: 'threaten',
  辱骂: 'insult',
  挑衅: 'provoke',
  挑战: 'challenge',
  勒索: 'extort',
  抢夺: 'snatch',
  挑拨: 'manipulate',
  迷惑: 'deceive',
  表白: 'confess_love',
  拥抱: 'embrace',
  安慰: 'comfort',
  道歉: 'apologize',
  和解: 'reconcile',
  结交: 'befriend',
  谈判: 'negotiate',
  结盟: 'ally',
  承诺: 'promise',
  背叛: 'betray',
  散播谣言: 'spread_rumor',
  贿赂: 'bribe',
  查看四周: 'look',
  停留: 'stay',
  前往: 'goto',
  快跑: 'sprint',
}

const UNKNOWN: ActionMeta = {
  label: '动作',
  category: 'other',
  categoryLabel: CATEGORY_LABELS.other,
  icon: CATEGORY_ICONS.other,
  description: '',
}

/** 按 action_id / verb / 中文标签解析动作元数据；未知动作保持原 verb。 */
export function actionMetaFor(actionId?: string, verb?: string): ActionMeta {
  const id = actionId?.trim() ?? ''
  const label = verb?.trim() ?? ''
  if (id && ACTION_META[id]) return ACTION_META[id]
  if (label && BY_LABEL.has(label)) return BY_LABEL.get(label)!
  if (label && VERB_ALIASES[label] && ACTION_META[VERB_ALIASES[label]]) {
    return ACTION_META[VERB_ALIASES[label]]
  }
  const english = label.toLowerCase()
  if (english && ACTION_META[english]) return ACTION_META[english]
  if (label) return { ...UNKNOWN, label }
  return id ? { ...UNKNOWN, label: id } : UNKNOWN
}

export function actionLabel(actionId?: string, verb?: string): string {
  return actionMetaFor(actionId, verb).label
}

/** 把文本里出现的英文 action_id 替换成中文动作名，用于角色卡反思、记忆和总结展示。 */
export function localizeActionIds(text: string): string {
  let result = text
  for (const [id, item] of Object.entries(ACTION_META)) {
    if (!result.includes(id)) continue
    const pattern = new RegExp(
      `(?<![A-Za-z0-9_])${id.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}(?![A-Za-z0-9_])`,
      'g'
    )
    result = result.replace(pattern, item.label)
  }
  for (const [verb, id] of Object.entries(VERB_ALIASES)) {
    if (verb === ACTION_META[id]?.label) continue
    const item = ACTION_META[id]
    if (item && result.includes(verb)) result = result.split(verb).join(item.label)
  }
  return result
}
