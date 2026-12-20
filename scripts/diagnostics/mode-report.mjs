// 读取一个小镇的存档与 Agent 轨迹，统计玩法/地图的智慧指标；可传两个目录做开关或模型对照。
// 用法：node scripts/diagnostics/mode-report.mjs <小镇目录> [--other <对照小镇目录>] [--out <JSON 路径>]
import fs from 'node:fs'
import path from 'node:path'

const args = process.argv.slice(2)
const town = args[0]
if (!town) {
  throw Error(
    '用法：node scripts/diagnostics/mode-report.mjs <小镇目录> [--other <对照小镇目录>] [--out <JSON 路径>]'
  )
}
const otherAt = args.indexOf('--other')
const other = otherAt >= 0 ? args[otherAt + 1] : null
const outAt = args.indexOf('--out')
const out = outAt >= 0 ? args[outAt + 1] : null
const INTERESTING_TRACE = [
  'mode_duty_missed',
  'growth_deferred_mode',
  'post_review_v2',
  'post_review',
  'calibration',
  'calibration_retry',
  'calibration_gave_up',
  'consolidation_v2',
  'lesson_lifecycle',
  'meta_learning',
  'lesson_effect_ignored_unreferenced',
  'lesson_helpful_without_applicability',
  'action_reflection_skipped',
  'no_action_reminder',
  'forced_wait',
  'lookup_guard',
  'survival_threat_retry',
  'environment_risk_retry',
  'environment_risk_accepted',
  'environment_risk_blocked',
  'caution_blocked',
  'lesson_unapplied',
]

function modeSummary(gameMode) {
  if (!gameMode || typeof gameMode !== 'object') return null
  const [kind] = Object.keys(gameMode)
  if (!kind) return null
  const state = gameMode[kind] ?? {}
  const summary = { kind }
  for (const key of [
    'seed',
    'phase',
    'day',
    'over',
    'winner',
    'ending',
    'elected',
    'appointed',
    'swordholder',
    'fuel',
    'food',
    'materials',
    'hope',
    'discontent',
    'insulation',
    'heat',
    'stress',
    'first_day',
  ]) {
    if (key in state) summary[key] = state[key]
  }
  if (Array.isArray(state.seats)) {
    summary.seats = state.seats.length
    summary.out = state.seats.filter((seat) => seat.out || seat.gone).length
  }
  if (Array.isArray(state.players)) {
    summary.players = state.players.length
    summary.fallen = state.players.filter((player) => player.fell).length
  }
  return summary
}

function agentSummary(agent) {
  const runtime = agent?.runtime ?? {}
  const sessions = Object.values(runtime.sessions ?? {})
  const lessons = { total: 0 }
  let outcomes = 0
  let calibration = 0
  let lifecycle = 0
  let meta = 0
  let helpful = 0
  let neutral = 0
  let harmful = 0
  let stagnation = 0
  let unapplied = 0
  const unappliedByLesson = {}
  let dailyCalls = 0
  let dailyTokens = 0
  for (const session of sessions) {
    dailyCalls += session.daily?.calls ?? 0
    dailyTokens += session.daily?.tokens ?? 0
    outcomes += session.outcome_records?.length ?? 0
    calibration += session.calibration_records?.length ?? 0
    lifecycle += session.lifecycle_records?.length ?? 0
    meta += session.meta_learning_records?.length ?? 0
    stagnation += session.stagnation_reviews?.length ?? 0
    for (const [id, count] of Object.entries(session.lesson_unapplied ?? {})) {
      unapplied += count
      unappliedByLesson[id] = (unappliedByLesson[id] ?? 0) + count
    }
    for (const lesson of Object.values(session.lessons ?? {})) {
      lessons.total += 1
      const status = lesson.status ?? 'unknown'
      lessons[status] = (lessons[status] ?? 0) + 1
      const usage = lesson.usage_stats ?? {}
      helpful += usage.helpful ?? 0
      neutral += usage.neutral ?? 0
      harmful += usage.harmful ?? 0
    }
  }
  const requests = runtime.requests ?? []
  const byKind = {}
  const byStatus = {}
  for (const request of requests) {
    const kind = request.kind ?? 'unknown'
    const status = request.status ?? 'unknown'
    byKind[kind] = (byKind[kind] ?? 0) + 1
    byStatus[status] = (byStatus[status] ?? 0) + 1
  }
  return {
    sessions: sessions.length,
    lifetime_calls: runtime.lifetime?.calls ?? 0,
    lifetime_tokens: runtime.lifetime?.tokens ?? 0,
    daily_calls: dailyCalls,
    daily_tokens: dailyTokens,
    outcomes,
    calibration,
    lifecycle,
    meta,
    stagnation_reviews: stagnation,
    lesson_unapplied: unapplied,
    lesson_unapplied_by_lesson: unappliedByLesson,
    lessons: { ...lessons, helpful, neutral, harmful },
    requests: requests.length,
    requests_by_kind: byKind,
    requests_by_status: byStatus,
  }
}

function traceSummary(dir) {
  const logs = path.join(dir, 'logs')
  const events = {}
  let lines = 0
  const files = fs.existsSync(logs)
    ? fs
        .readdirSync(logs)
        .filter((name) => /^resident-agent-.*\.jsonl$/.test(name))
        .sort()
    : []
  for (const file of files) {
    const text = fs.readFileSync(path.join(logs, file), 'utf8')
    for (const line of text.split(/\r?\n/)) {
      if (!line.trim()) continue
      let row
      try {
        row = JSON.parse(line)
      } catch {
        continue
      }
      const event = row.trace?.event
      if (typeof event !== 'string') continue
      lines += 1
      events[event] = (events[event] ?? 0) + 1
    }
  }
  const interesting = {}
  for (const name of INTERESTING_TRACE) if (events[name]) interesting[name] = events[name]
  return { files: files.length, lines, events, interesting }
}

function report(dir) {
  const file = path.join(dir, 'world.json')
  if (!fs.existsSync(file)) throw Error(`找不到存档：${file}`)
  const save = JSON.parse(fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, ''))
  const world = save.world ?? {}
  const actors = Object.values(world.actors ?? {})
  const agents = agentSummary(save.resident_agent)
  const traces = traceSummary(dir)
  return {
    town: dir,
    generated_at: new Date().toISOString(),
    prefab: save.world_settings?.prefab_setup?.plan?.prefab ?? null,
    world_minutes: world.minutes ?? null,
    mode: modeSummary(world.game_mode),
    actors: {
      total: actors.length,
      dead: actors.filter((actor) => actor.needs?.body?.dead).length,
    },
    agents,
    trace: traces.interesting,
    trace_events: traces.events,
    agent_trace_files: traces.files,
  }
}

function numericSummary(r) {
  const flat = {
    lifetime_calls: r.agents.lifetime_calls,
    lifetime_tokens: r.agents.lifetime_tokens,
    daily_calls: r.agents.daily_calls,
    daily_tokens: r.agents.daily_tokens,
    outcomes: r.agents.outcomes,
    lessons: r.agents.lessons.total,
    lesson_helpful: r.agents.lessons.helpful,
    lesson_harmful: r.agents.lessons.harmful,
    stagnation_reviews: r.agents.stagnation_reviews,
    lesson_unapplied: r.agents.lesson_unapplied,
    requests: r.agents.requests,
    dead: r.actors.dead,
  }
  for (const [name, count] of Object.entries(r.trace ?? {})) flat[`trace_${name}`] = count
  return flat
}

const result = { report: report(town) }
if (other) {
  const control = report(other)
  const a = numericSummary(result.report)
  const b = numericSummary(control)
  const diff = {}
  for (const key of new Set([...Object.keys(a), ...Object.keys(b)]))
    diff[key] = (b[key] ?? 0) - (a[key] ?? 0)
  result.other = control
  result.diff = diff
}
const text = JSON.stringify(result, null, 2) + '\n'
if (out) {
  fs.mkdirSync(path.dirname(out), { recursive: true })
  fs.writeFileSync(out, text)
  console.log(`已写入 ${out}`)
} else {
  console.log(text)
}
