// Makes noise.json from EasyList and EasyPrivacy: node ext/rules/make.mjs. Run it before a release; nothing fetches it later.
// Kept: whole hosts that serve ads or count visitors, and the exceptions that keep pages working.
// Left out: rules that look for words in any address. They break pages and add little.
import { writeFileSync } from 'node:fs'
import { join } from 'node:path'

const LISTS = ['https://easylist.to/easylist/easylist.txt', 'https://easylist.to/easylist/easyprivacy.txt']
const TYPES = { script: 'script', image: 'image', stylesheet: 'stylesheet', xmlhttprequest: 'xmlhttprequest', subdocument: 'sub_frame', ping: 'ping', media: 'media', font: 'font', websocket: 'websocket', object: 'object', other: 'other' }

// These ask whether he is a person, or whether a payment is his. Without them a site shuts him out, and an agent would dodge a check.
const CHECKS = /captcha|perimeterx|px-(cloud|cdn|client)|pxchk|datadome|captcha-delivery|arkose|kasada|geetest|threatmetrix|online-metrix|riskified|signifyd|iovation|iesnare|seondf|[.|](forter|sift|siftscience|human|humansecurity)\.com|[.|]seon\.io|imperva|incapsula|kaptcha|cdn-cgi/

/** One line of a list, or null for what this can't say. */
function read(line) {
  const [, allow, address, how = ''] = /^(@@)?(\|\|[^$]+?)(?:\$([\w~,=|.-]+))?$/.exec(line) || []
  if (!address || /[^\x21-\x7e]/.test(address)) return null
  const f = { allow: !!allow, address, host: /^\|\|([a-z0-9.-]+\.[a-z0-9-]+)(?=[/^*]|$)/.exec(address)?.[1], types: [], in: [], out: [] }
  f.whole = address === `||${f.host}^`
  for (const o of how ? how.split(',') : []) {
    if (o === 'third-party') f.third = true
    else if (o.startsWith('domain=')) for (const d of o.slice(7).split('|')) d[0] === '~' ? f.out.push(d.slice(1)) : f.in.push(d)
    else if (TYPES[o]) f.types.push(TYPES[o])
    else return null
  }
  return f.host && ![...f.in, ...f.out].some(d => d.includes('*')) ? f : null
}

const texts = await Promise.all(LISTS.map(async url => {
  const r = await fetch(url)
  if (!r.ok) throw new Error(`${url}: ${r.status}`)
  return r.text()
}))
const versions = texts.map(t => `${/^! Title: (.*)/m.exec(t)[1]} ${/^! Version: (.*)/m.exec(t)[1]}`)
const all = texts.join('\n').split('\n').filter(l => /^(@@)?\|\|/.test(l)).map(l => read(l.trim())).filter(f => f && (f.allow || !CHECKS.test(f.address)))

const groups = new Map() // the same conditions → hosts
for (const f of all) {
  if (f.allow || !f.whole) continue
  // The site of an ad company still has to work when he visits it. A part of a site that only counts or advertises has no visitors.
  const others = f.third || f.host.split('.').length < 3
  const key = JSON.stringify([f.types.toSorted(), f.in.toSorted(), f.out.toSorted(), others ? 'thirdParty' : ''])
  groups.has(key) ? groups.get(key).add(f.host) : groups.set(key, new Set([f.host]))
}
const covered = (set, host) => host.split('.').some((_, i, all) => i && set.has(all.slice(i).join('.')))
const everywhere = groups.get('[[],[],[],""]')
const blocked = new Set([...groups.values()].flatMap(g => [...g]))
const rules = [...groups].map(([key, hosts]) => {
  const [resourceTypes, initiatorDomains, excludedInitiatorDomains, domainType] = JSON.parse(key)
  // What a shorter name in the list has already isn't needed.
  const requestDomains = [...hosts].filter(h => !covered(hosts, h) && (hosts === everywhere || !everywhere.has(h) && !covered(everywhere, h))).sort()
  return { priority: 1, action: { type: 'block' }, condition: { requestDomains, ...some({ domainType, resourceTypes, initiatorDomains, excludedInitiatorDomains }) } }
}).filter(r => r.condition.requestDomains.length)
// A script or picture that only follows him, on a host that others need: the list says so for other sites only.
for (const f of all) {
  if (f.allow || f.whole || !f.third || f.in.length || covered(everywhere, f.host)) continue
  rules.push({ priority: 1, action: { type: 'block' }, condition: { urlFilter: f.address, domainType: 'thirdParty', ...some({ resourceTypes: f.types, excludedInitiatorDomains: f.out }) } })
}
for (const f of all) {
  if (!f.allow || !(blocked.has(f.host) || covered(blocked, f.host))) continue
  rules.push({ priority: 2, action: { type: 'allow' }, condition: { ...(f.whole ? { requestDomains: [f.host] } : { urlFilter: f.address, requestDomains: [f.host] }), ...some({ resourceTypes: f.types, initiatorDomains: f.in, excludedInitiatorDomains: f.out }) } })
}
function some(o) {
  return Object.fromEntries(Object.entries(o).filter(([, v]) => v.length))
}
writeFileSync(join(import.meta.dirname, 'noise.json'), `[\n${rules.map((r, i) => JSON.stringify({ id: i + 1, ...r })).join(',\n')}\n]\n`)
console.log(versions.join(', '), `${rules.length} rules, ${rules.reduce((n, r) => n + (r.action.type === 'block' && r.condition.requestDomains?.length || 0), 0)} hosts`)
