// A small daemon that follows docs/WORKSPACE.md, for the panel's tests. It listens where the real one does, so that the real native
// host talks to it. Like the real one it refuses arguments it doesn't know.
import { createServer } from 'node:net'
import { rmSync } from 'node:fs'

const ARGS = {
  'site.list': '', 'memory.privacy': '',
  'task.list': 'project archived limit', 'task.get': 'id before limit', 'task.new': 'text title project engine model access source data',
  'task.set': 'id title project engine model access archived seen', 'task.send': 'id text data now', 'task.stop': 'id',
  'far.jobs': '', 'far.get': 'id before stop wake',
  'project.list': '', 'project.put': 'id name folder archived', 'draft.get': 'place', 'draft.put': 'place text data',
  'blob.put': 'id type name at data last', 'blob.get': 'id at', 'page.pdf': 'blob path attachment', 'ask.list': '', 'ask.get': 'id', 'ask.answer': 'id hash choice text took grant',
  'engine.list': '', 'engine.check': 'id', 'engine.enable': 'id enabled', 'engine.handoff': 'id engine text model review', 'engine.later': 'id cancel', 'engine.preview': 'id engine model text data remove', 'memory.search': 'query kinds only project site domain since until limit wrap prefix pinned', 'memory.note.get': 'id path', 'memory.get': 'id', 'memory.project': 'project', 'memory.pack': 'task project site query max_tokens', 'history.get': 'id url wrap', 'skill.list': '', 'thread.list': '', 'look.list': '', 'wall.list': '', 'wall.look': 'keys open', 'wall.steps': 'key', 'wall.take': 'key back', 'app.search': 'service query limit task', 'routine.budget': '', 'routine.budget.set': 'runs_day runs_week minutes_run minutes_day minutes_week tokens_day tokens_week cents_day cents_week tz reset', 'look.job': 'id', 'thread.act': 'id action text', 'desk.state': '', 'desk.pages': 'off number', 'agents.state': '', 'agents.pause': '', 'agents.go': '', 'history.search': 'query kinds only project site domain since until limit wrap prefix pinned', 'receipt.list': 'task state before', 'receipt.resolve': 'id outcome', 'grant.list': 'task', 'grant.revoke': 'id',
}
const now = () => Date.now() / 1000

export class Fake {
  constructor(home, { without = [] } = {}) {
    this.path = home + '/bloodline.front'
    this.without = new Set(without)
    this.links = new Set()
    Object.assign(this, { tasks: new Map(), messages: new Map(), projects: new Map(), drafts: new Map(), asks: new Map(), blobs: new Map(), done: new Map(), receipts: new Map(), grants: new Map(), threads: [], far: [], skills: [], engines: [], theme: null })
    this.pages = { off: false, number: 0 }
    this.refuse = null // why this Chrome may not see anything
    this.calls = []
    this.seq = 0
    this.last = 0
    this.paused = false
    /** Set to a function to hold back or change answers: (op, arg) → a promise, or undefined. */
    this.before = null
    /** The same, once it is done and not yet answered. */
    this.after = null
  }
  async open() {
    rmSync(this.path, { force: true })
    this.server = createServer(link => this.serve(link))
    await new Promise(done => this.server.listen(this.path, done))
  }
  close() {
    for (const l of this.links) l.destroy()
    return new Promise(done => this.server.close(done))
  }
  serve(link) {
    this.links.add(link)
    link.scopes = []
    link.setEncoding('utf8')
    let text = ''
    link.on('data', async d => {
      text += d
      for (let i; (i = text.indexOf('\n')) >= 0; ) {
        const { id, op, arg = {} } = JSON.parse(text.slice(0, i))
        text = text.slice(i + 1)
        let out
        try {
          out = { id, ok: await this.call(op, arg, link) }
        } catch (e) {
          if (!e.code) throw e
          out = { id, error: { code: e.code, message: e.message } }
        }
        link.destroyed || link.write(JSON.stringify(out) + '\n')
      }
    })
    link.on('close', () => this.links.delete(link))
    link.on('error', () => {})
  }
  async call(op, arg, link) {
    this.calls.push({ op, arg, at: Date.now() })
    if (op === 'hello') return this.refuse ? this.fail('unpaired', this.refuse) : {}
    if (this.refuse) this.fail('unpaired', this.refuse)
    if (op === 'watch') {
      if (!arg.scopes?.length) this.fail('arguments', '"scopes" is needed.')
      link.scopes = arg.scopes
      return { protocol: 1, version: 'fake', seq: this.seq, ...(this.forgot && { forgot: this.forgot }) }
    }
    if (this.without.has(op) || !(op in ARGS)) this.fail('unknown', `Unknown operation: ${op}`)
    const { key, ...rest } = arg
    for (const k of Object.keys(rest)) if (!ARGS[op].split(' ').includes(k)) this.fail('arguments', `unknown field \`${k}\``)
    await this.before?.(op, rest)
    if (key && this.done.has(key)) return this.done.get(key)
    const answer = this[op.replace('.', '_')](rest)
    if (key) this.done.set(key, answer)
    await this.after?.(op)
    return answer
  }
  fail(code, message) {
    throw Object.assign(new Error(message), { code })
  }
  tell(scope, more) {
    const wants = s => s === scope || (s.endsWith('*') && scope.startsWith(s.slice(0, -1)))
    for (const l of this.links) if (l.scopes.some(wants)) l.write(JSON.stringify({ scope, ...more }) + '\n')
  }
  changed(scope, kind, id, now) {
    this.tell(scope, { seq: ++this.seq, kind, id: String(id), now })
  }

  // ---- for the tests
  task(more = {}) {
    const id = more.id || 't' + ++this.last
    const t = { id, project: null, title: 'Task ' + id, state: 'idle', line: '', engine: null, model: null, access: 'guard', source: 'user', made: now(), changed: now(), seen: 0, archived: false, ...this.tasks.get(id), ...more }
    this.tasks.set(id, t)
    if (!this.messages.has(id)) this.messages.set(id, [])
    this.changed('tasks', 'task', id, t)
    this.changed('task:' + id, 'task', id, t)
    return t
  }
  say(task, role, text, more = {}) {
    const m = { id: ++this.last, at: now(), role, state: 'done', text, data: {}, ...more }
    this.messages.get(task).push(m)
    this.changed('task:' + task, 'message', m.id, m)
    return m
  }
  write(task, m, more) {
    Object.assign(m, more)
    this.changed('task:' + task, 'message', m.id, m)
  }
  live(task, message, add) {
    this.tell('task:' + task, { live: { message, add } })
  }
  ask(more = {}) {
    const id = more.id || 'q' + ++this.last
    const a = { id, kind: 'question', source: more.task ? 'task:' + more.task : 'claude:1', task: null, title: 'Which one?', words: '', facts: [], marks: [], choices: [{ key: 'a', label: 'This' }, { key: 'b', label: 'That' }], free: false, picture: null, default: null, made: now(), state: 'open', ...this.asks.get(id), ...more }
    a.hash = `h${++this.last}`
    this.asks.set(id, a)
    this.changed('asks', 'ask', id, a)
    return a
  }
  allow(g) {
    this.grants.set(g.id, g)
    this.changed('asks', 'grant', g.id, g.revoked || !g.remaining ? null : g)
  }
  receipt(more) {
    const id = more.id || 'r' + ++this.last
    const r = { id, answer: 'q', task: null, source: '', made: now(), request: [], state: 'sent', status: 200, ended: now(), check: null, resolved: null, ...this.receipts.get(id), ...more }
    this.receipts.set(id, r)
    if (r.task) this.changed('task:' + r.task, 'receipt', id, r)
    this.changed('asks', 'receipt', id, r)
    return r
  }
  withdraw(id) {
    this.asks.get(id).state = 'withdrawn'
    this.changed('asks', 'ask', id, null)
  }

  // ---- operations
  site_list() { return this.blocked || [] }
  memory_privacy() { return { blocked: [] } }
  task_list({ project, archived = false, limit = 200 }) {
    return [...this.tasks.values()].filter(t => t.archived === archived && (!project || t.project === project)).sort((a, b) => b.changed - a.changed).slice(0, Math.min(limit, 1000))
  }
  task_get({ id, before = Infinity, limit = 50 }) {
    if (!this.tasks.has(id)) this.fail('missing', 'There is no such task.')
    const all = this.messages.get(id).filter(m => m.id < before)
    return { task: this.tasks.get(id), messages: all.slice(-limit), more: all.length > limit }
  }
  task_new({ text = '', title, data, ...more }) {
    const t = this.task({ title: title || text.split('\n')[0].slice(0, 80) || 'New task', state: 'queued', ...more })
    if (text) this.say(t.id, 'user', text, { data: data || {}, state: 'queued' })
    return t
  }
  task_set({ id, seen, ...more }) {
    if (!this.tasks.has(id)) this.fail('missing', 'There is no such task.')
    return this.task({ id, ...more, ...(seen ? { seen: now() } : {}) })
  }
  task_send({ id, text, data }) {
    return { message: this.say(id, 'user', text, { data: data || {}, state: 'queued' }).id }
  }
  task_stop({ id }) {
    return this.task({ id, state: 'stopped', line: '', changed: now() })
  }
  project_list() {
    return [...this.projects.values()]
  }
  project_put({ id = 'p' + ++this.last, name, folder = null, archived = false }) {
    const p = { id, name, folder, archived }
    this.projects.set(id, p)
    this.changed('tasks', 'project', id, p)
    return p
  }
  draft_get({ place }) {
    return this.drafts.get(place) || { text: '', data: {} }
  }
  draft_put({ place, text = '', data = {} }) {
    if (text || Object.keys(data).length) this.drafts.set(place, { text, data })
    else this.drafts.delete(place)
    this.changed('drafts', 'draft', place, { text, data })
    return {}
  }
  blob_put({ id = 'b' + ++this.last, type = '', name = '', at = 0, data, last = false }) {
    const b = this.blobs.get(id) || { type, name, data: Buffer.alloc(0) }
    b.data = Buffer.concat([b.data.subarray(0, at), Buffer.from(data, 'base64')])
    b.whole = last
    this.blobs.set(id, b)
    return { id, size: b.data.length }
  }
  blob_get({ id, at = 0 }) {
    const b = this.blobs.get(id)
    if (!b?.whole) this.fail('missing', 'There is no such record.')
    const part = b.data.subarray(at, at + 128 * 1024)
    return { type: b.type, name: b.name, size: b.data.length, at, data: part.toString('base64'), last: at + part.length >= b.data.length }
  }
  ask_list() {
    return [...this.asks.values()].filter(a => a.state === 'open').sort((a, b) => a.made - b.made)
  }
  ask_get({ id }) {
    return this.asks.get(id) || this.fail('missing', 'There is no such question.')
  }
  ask_answer({ id, hash, choice, text = null, took = null, grant = 0 }) {
    const a = this.ask_get({ id })
    if (a.hash !== hash) this.fail('stale', 'The question changed. Look at it again.')
    if (a.state !== 'open') this.fail('stale', 'That question is no longer open.')
    if (!a.choices.some(c => c.key === choice) && !(a.free && text !== null)) this.fail('arguments', 'That isn’t one of the choices.')
    if (!a.free && text !== null && (!a.editable || choice !== 'yes' || !text)) this.fail('arguments', 'Only a message draft can be edited. Use up to 4000 bytes.')
    if (grant && (!a.grant || choice !== 'yes' || text !== null || !a.task)) this.fail('forbidden', 'This action needs a separate answer each time.')
    if (grant) this.allow({ id, task: a.task, total: grant, remaining: grant, revoked: false, to: a.grant.to })
    Object.assign(a, { state: 'answered', choice, text, took })
    this.changed('asks', 'ask', id, null)
    return {}
  }
  engine_list() {
    return this.engines
  }
  engine_check() {
    for (const e of this.engines) Object.assign(e, { checked: now() }, this.signed?.[e.id])
    this.changed('engines', 'engine', 'all', {})
    return this.engines
  }
  engine_enable({ id, enabled = true }) {
    const e = this.engines.find(e => e.id === id)
    if (enabled && e.state !== 'ready') this.fail('blocked', e.why)
    e.enabled = enabled
    this.changed('engines', 'engine', id, e)
    return e
  }
  engine_handoff({ id, engine, text, review }) {
    if (this.tasks.get(id).state !== 'stuck') this.fail('missing', 'There is no such record.')
    const input = `${text}\n\n[the last answer]${this.version || ''}`
    if (!review) return { engine, model: null, access: 'read', input, review: 'r:' + input }
    if (review !== 'r:' + input) this.fail('stale', 'Review the handoff again.')
    this.task({ id, state: 'stopped', line: 'It went on in a new task' })
    return this.task_new({ text, engine, access: 'read' })
  }
  engine_later({ id, cancel }) {
    const t = this.tasks.get(id)
    if (cancel) return this.task({ id, state: 'stopped', line: 'It doesn’t go on by itself' }), {}
    if (t.state !== 'stuck' && !/^Goes on by itself/.test(t.line)) this.fail('stale', 'This task isn’t held up by a limit.')
    this.task({ id, state: 'idle', line: 'Goes on by itself when the plan is free again' })
    return { at: this.engines.find(e => e.id === t.engine).retryAt + 120 }
  }
  engine_preview({ id, engine, text = '', data = {} }) {
    engine ||= this.tasks.get(id)?.engine || this.engines.find(e => e.enabled).id
    return { destination: 'Anthropic', billing: 'Signed-in plan', engine, model: null, data: { ...data, review: 'r' }, notes: this.notes || [], input: text + (data.attach || []).map(a => `\n[${a.title}]`).join('') }
  }
  /** What is kept: { id, kind: note, memory or snapshot, title, text, url }. */
  memory_search({ query, kinds, limit = 20 }) {
    const hits = (this.kept || []).filter(d => (!kinds || kinds.includes(d.kind)) && `${d.title} ${d.text}`.toLowerCase().split(/\W+/).some(w => query && w.startsWith(query.toLowerCase())))
    return { query, ms: 0, hits: (query ? hits : this.kept || []).slice(0, limit).map(d => ({ id: d.id, kind: d.kind, title: d.title, url: d.url || '', snippet: d.text.slice(0, 300) })) }
  }
  one({ id }) {
    return (this.kept || []).find(d => d.id === id) || this.fail('missing', 'There is no such record.')
  }
  'memory_note.get'(a) {
    return { ...this.one(a) }
  }
  memory_get(a) {
    const { text, ...more } = this.one(a)
    return { ...more, body: text }
  }
  history_get(a) {
    return this.one(a)
  }
  memory_project({ project }) {
    return { id: project, name: this.projects.get(project)?.name, pack: 'Tests run with npm test', tokens: 6 }
  }
  memory_pack() {
    return { pack: '', tokens: 0, facts: [] }
  }
  wall_list() {
    return this.wall || []
  }
  wall_look() {
    return {}
  }
  wall_steps() {
    return []
  }
  wall_take() {
    return {}
  }
  app_search({ service, query }) {
    return { items: (this.mails || []).filter(m => m.text.includes(query)).map(m => ({ service, ...m })) }
  }
  look_job({ id }) {
    return this.jobs?.[id] || this.fail('missing', 'There is no such job.')
  }
  look_list() {
    return this.sessions || []
  }
  skill_list() {
    return this.skills
  }
  far_jobs() {
    return this.far
  }
  far_get() {
    return { messages: [{ id: 1, user: false, text: '<b id=bad>Done</b>' }], more: false }
  }
  thread_list() {
    return this.threads
  }
  thread_act({ id, action, text }) {
    if (id.startsWith('t3:')) return action === 'open' ? { url: `${this.t3}/local/${id.slice(3)}` } : {}
    if (action !== 'open') this.fail('blocked', 'It runs in a terminal, which takes this only from its own window.')
    return { why: 'Its terminal is closed. This goes on with it.', command: `claude --resume ${id.slice(7)}` }
  }
  desk_state() {
    return { quiet: false, why: null, theme: this.theme && { mode: 'dark', colors: this.theme }, panel: null, pages: this.pages }
  }
  desk_pages(pages) {
    return (this.pages = pages)
  }
  agents_state() {
    return { paused: this.paused }
  }
  agents_pause() {
    this.paused = true
    return {}
  }
  agents_go() {
    this.paused = false
    return {}
  }
  history_search({ query = '' }) {
    return { query, ms: 0, hits: [] }
  }
  receipt_list({ task }) {
    return [...this.receipts.values()].filter(r => !task || r.task === task).reverse()
  }
  receipt_resolve({ id, outcome }) {
    this.receipt({ id, state: outcome, resolved: now() })
    return {}
  }
  grant_list({ task }) {
    return [...this.grants.values()].filter(g => !g.revoked && g.remaining && (!task || g.task === task))
  }
  grant_revoke({ id }) {
    this.allow({ ...this.grants.get(id), revoked: true })
    return {}
  }
}
