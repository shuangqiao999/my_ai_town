import fs from 'node:fs'
import path from 'node:path'

const town = process.argv[2]
if (!town)
  throw Error('用法：node scripts/diagnostics/social-overlap.mjs <小镇目录> [--out <日志路径>]')
const outAt = process.argv.indexOf('--out')
const out =
  outAt >= 0
    ? process.argv[outAt + 1]
    : path.join(town, 'logs', `social-diagnostic-${Date.now()}.json`)

const world = JSON.parse(fs.readFileSync(path.join(town, 'world.json'), 'utf8'))
const actors = Object.values(world.world?.actors ?? {}).map((actor) => ({
  id: actor.id,
  name: actor.name,
  dead: Boolean(actor.needs?.body?.dead),
  locale: actor.locus?.locale ?? '',
}))
const names = new Map(actors.map((actor) => [actor.id, actor.name]))

const pairs = new Map()
const event = (fact) => {
  const objects = Array.isArray(fact.objects) ? fact.objects : []
  const others = objects.filter((object) => names.has(object) && object !== fact.actor)
  for (const other of others) {
    const key = [fact.actor, other].sort().join('|')
    const item = pairs.get(key) ?? {
      a: key.split('|')[0],
      b: key.split('|')[1],
      presence_arrived: 0,
      presence_left: 0,
      speech: 0,
      interaction: 0,
      locales: new Map(),
      first_at: fact.at,
      last_at: fact.at,
    }
    item.first_at = Math.min(item.first_at, fact.at)
    item.last_at = Math.max(item.last_at, fact.at)
    if (fact.kind === 'presence') {
      const marker = objects.find((object) => object.startsWith('presence:'))
      if (marker === 'presence:arrived') item.presence_arrived += 1
      if (marker === 'presence:left') item.presence_left += 1
      const locale = objects.find((object) => object !== other && !object.startsWith('presence:'))
      if (locale) item.locales.set(locale, (item.locales.get(locale) ?? 0) + 1)
    }
    if (fact.kind === 'speech') item.speech += 1
    if (fact.kind === 'interaction') item.interaction += 1
    pairs.set(key, item)
  }
}

const historyDir = path.join(town, 'history')
for (const file of fs.existsSync(historyDir)
  ? fs
      .readdirSync(historyDir)
      .filter((name) => name.endsWith('.jsonl'))
      .sort()
  : []) {
  for (const line of fs.readFileSync(path.join(historyDir, file), 'utf8').split(/\r?\n/)) {
    if (!line.trim()) continue
    let row
    try {
      row = JSON.parse(line)
    } catch {
      continue
    }
    if (row.event?.fact) {
      event({ ...row.event.fact, actor: row.event.actor })
    }
  }
}

const report = {
  generated_at: new Date().toISOString(),
  town,
  actors,
  pairs: [...pairs.values()].map((item) => ({
    ...item,
    a_name: names.get(item.a),
    b_name: names.get(item.b),
    locales: Object.fromEntries(item.locales),
  })),
  summary: {
    actor_count: actors.length,
    alive_count: actors.filter((actor) => !actor.dead).length,
    observed_pairs: pairs.size,
    total_presence: [...pairs.values()].reduce(
      (n, item) => n + item.presence_arrived + item.presence_left,
      0
    ),
    total_speech: [...pairs.values()].reduce((n, item) => n + item.speech, 0),
    total_interactions: [...pairs.values()].reduce((n, item) => n + item.interaction, 0),
  },
}

fs.mkdirSync(path.dirname(out), { recursive: true })
fs.writeFileSync(out, JSON.stringify(report, null, 2) + '\n')
console.log(JSON.stringify({ out, summary: report.summary, pairs: report.pairs }, null, 2))
