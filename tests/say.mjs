// What the reader makes of 230 sentences a small model wrote without knowing the rules, with what it meant by each (tests/say.json).
// It was put right after each third of them, so this holds it where it is. To learn how good it is, score sentences it has never seen:
// `node tests/say.mjs FILE.json`. With BLOODLINE set, the real daemon has to take every schedule and mean the same by it.
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import assert from 'node:assert/strict'
import { editable, interval, read, when } from '../ext/panel/say.js'

const now = new Date(2026, 11, 28, 14, 30) // a Monday
const own = process.argv[2]
const all = JSON.parse(readFileSync(own || join(import.meta.dirname, 'say.json'), 'utf8'))
const DAYS = ['sunday', 'monday', 'tuesday', 'wednesday', 'thursday', 'friday', 'saturday']
const numbers = (f, from, to) => (f === '*' ? '*' : [...new Set(f.split(',').flatMap(p => {
  const [range, step = 1] = p.split('/')
  const [a, b = p.includes('/') ? to : a] = range === '*' ? [from, to] : range.split('-').map(Number)
  return Array.from({ length: Math.floor((b - a) / step) + 1 }, (_, i) => (a + i * step) % (to === 7 ? 7 : 100))
}))].sort((a, b) => a - b).join())
const norm = cron => cron.trim().split(/\s+/).map((f, i) => numbers(f, ...[[0, 59], [0, 23], [1, 31], [1, 12], [0, 7]][i])).join(' ')
function cron(s) {
  if (!s || /^[\d*]/.test(s)) return s
  const [, which, h, m] = s.match(/^(.*) at (\d+):(\d+)$/) || []
  if (!which) return null
  if (which.startsWith('on the')) return `${+m} ${h} ${which.match(/\d+/g).join()} * *`
  const day = which.replace('every ', '')
  return `${+m} ${h} * * ${{ day: '*', weekday: '1-5', weekend: '0,6' }[day] ?? day.split(',').map(d => DAYS.indexOf(d)).join()}`
}
const n = { right: 0, asks: 0, noted: 0, silent: 0 }
const silent = []
for (const x of all) {
  const got = read(x.say, { now })
  const [mine, every] = [cron(got.schedule), interval(got.schedule)]
  const seconds = /^\*\/\d+ \* \* \* \*$/.test(x.cron || '') ? 60 * x.cron.match(/\d+/)[0] : /^\d+ \* \* \* \*$/.test(x.cron || '') ? 3600 : x.every_seconds
  const right = x.kind === 'unclear' || x.vague ? !got.schedule || got.assumed.length
    : x.cron || seconds ? (seconds && every === seconds) || (x.cron && mine && norm(mine) === norm(x.cron))
    : ['page', 'file', 'task'].includes(x.kind) ? got.kind === x.kind : !got.schedule || got.assumed.length
  const how = right ? 'right' : !got.schedule ? 'asks' : got.assumed.length ? 'noted' : 'silent'
  n[how]++
  if (how === 'silent') silent.push(x.say)
  if (own && !right) console.log(`${how}: ${x.say}\n   ${JSON.stringify([x.kind, x.cron, x.every_seconds])} but ${JSON.stringify([got.kind, got.schedule, got.missing, got.unclear, got.assumed])}`)
}
console.log(`${all.length} sentences. Right ${n.right}. Asks instead of guessing ${n.asks}. Wrong, and shows what it took for granted ${n.noted}. Wrong without a word ${n.silent}`)
if (own) process.exit()
// These it does right, by counting weeks and days from a first time. The one who wrote them thought it can't be done.
assert(silent.every(s => /^every (other|\d+) |^every 6 hours between/i.test(s)), silent.join('\n'))
assert(n.right >= 202, 'no worse than before')

// What stands in a field can be read again and means the same.
for (const x of all) {
  const { schedule, start } = read(x.say, { now })
  const again = schedule && !start && when(editable(schedule), now).schedule
  if (again) assert.equal(cron(again) || again, cron(schedule) || schedule, `${x.say}: ${editable(schedule)}`)
  else assert(!schedule || start, x.say)
}
if (process.env.BLOODLINE) {
  const home = mkdtempSync(join(tmpdir(), 'bl-say-'))
  const env = { ...process.env, BLOODLINE_HOME: home }
  const times = new Set(all.map(x => read(x.say, { now }).schedule).filter(Boolean))
  try {
    for (const schedule of times) {
      const { next } = JSON.parse(execFileSync(process.env.BLOODLINE, ['ws', 'routine.preview', JSON.stringify({ schedule, now: now / 1000, count: 1 })], { env, stdio: ['ignore', 'pipe', 'pipe'] }))
      const at = new Date(next[0].at * 1000)
      if (interval(schedule)) assert.equal(at - now, interval(schedule) * 1000, schedule)
      else for (const [i, v] of [at.getMinutes(), at.getHours(), at.getDate(), at.getMonth() + 1, at.getDay()].entries()) {
        const f = norm(cron(schedule)).split(' ')[i]
        assert(f === '*' || f.split(',').includes(String(v)), `${schedule}: ${at}`)
      }
    }
  } finally {
    execFileSync(process.env.BLOODLINE, ['stop', '--force'], { env })
    rmSync(home, { recursive: true, force: true })
  }
  console.log(`The daemon takes all ${times.size} schedules and means the same.`)
}
