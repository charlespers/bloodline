// The captions of the video in this document, as rows with their time, and its player for the panel. Run only once he asks. It reads
// what the page names itself: a <track>, the caption files in a stream's list, or YouTube's own transcript. The video is never loaded
// or played for it, and the page's rules for other sites hold for every address in here. Agents' `read` uses the same file.
globalThis.__blReel ??= (() => {
  const wait = ms => new Promise(done => setTimeout(done, ms))
  const LARGEST = 6e6
  async function get(url) {
    if (!/^(https?|blob):/.test(url)) return ''
    const stop = new AbortController()
    const late = setTimeout(() => stop.abort(), 8000)
    try {
      const r = await fetch(url, { signal: stop.signal })
      const text = r.ok ? await r.text() : ''
      return text.length > LARGEST ? '' : text
    } catch {
      return ''
    } finally {
      clearTimeout(late)
    }
  }

  // ---- what caption files look like
  const time = t => t.trim().replace(',', '.').split(':').reduce((n, part) => n * 60 + parseFloat(part), 0)
  const SIGNS = { amp: '&', lt: '<', gt: '>', nbsp: ' ', quot: '"', lrm: '', rlm: '' }
  const plain = t => t.replace(/<[^<>]*>/g, '').replace(/\{\\[^}]*\}/g, '').replace(/&(?:#(\d+)|(\w+));/g, (all, n, name) => (n ? String.fromCodePoint(Math.min(n, 0x10ffff)) : SIGNS[name] ?? all))
  /** WebVTT and SubRip. */
  function cues(text) {
    const out = []
    for (const block of text.replace(/\r\n?/g, '\n').split(/\n{2,}/)) {
      const lines = block.split('\n')
      const i = lines.findIndex(l => l.includes('-->'))
      if (i < 0) continue
      const [from, to] = lines[i].split('-->')
      const [at, end] = [time(from), time(to.trim().split(/\s/)[0])]
      if (at >= 0 && end >= at) out.push({ at, end, text: plain(lines.slice(i + 1).join('\n')).trim() })
    }
    return out
  }
  /** Rows of a sentence or two. Captions that roll say each line twice, and a row for every few words would be tiring to read. */
  function rows(all) {
    const out = []
    let before = []
    for (const c of all.sort((a, b) => a.at - b.at)) {
      const lines = c.text.split('\n').map(l => l.replace(/\s+/g, ' ').trim()).filter(Boolean)
      const fresh = [...lines]
      while (fresh.length && before.includes(fresh[0]) && (lines.length > 1 || c.end - c.at < 0.1)) fresh.shift()
      before = lines
      const text = fresh.join(' ')
      const last = out.at(-1)
      if (!text) {
        if (last) last.end = Math.max(last.end, c.end)
        continue
      }
      const over = last && (c.at - last.end > 2 || c.end - last.at > 20 || last.text.length + text.length > 200 || (last.text.length > 60 && /[.!?…。！？]["'”’)\]]*$/.test(last.text)))
      if (!last || over) out.push({ at: c.at, end: c.end, text })
      else Object.assign(last, { end: Math.max(last.end, c.end), text: `${last.text} ${text}` })
    }
    return out
  }

  // ---- which video
  function videos(root = document) {
    const own = [...root.querySelectorAll('video')]
    // Players made as elements of their own keep it inside.
    for (const e of root.querySelectorAll('*')) if (e.localName.includes('-') && e.shadowRoot) own.push(...videos(e.shadowRoot))
    return own
  }
  const worth = v => (v.textTracks?.length ? 4 : 0) + (v.paused === false && !v.muted ? 4 : 0) + (v.loop && v.muted ? -4 : 0) + Math.min(3, ((v.clientWidth || 0) * (v.clientHeight || 0)) / 2e5)
  const best = () => videos().sort((a, b) => worth(b) - worth(a))[0]

  // ---- where captions can be
  const tube = () => {
    const u = new URL(location.href)
    if (!/(^|\.)youtube(-nocookie)?\.com$/.test(u.hostname)) return null
    return u.searchParams.get('v') || u.pathname.match(/^\/(?:embed|shorts|live)\/([\w-]{6,})/)?.[1] || null
  }
  /** The value after `"key":` in a script of the page, read as data and not run. */
  function after(text, key) {
    const at = text.indexOf(`"${key}":[`)
    if (at < 0) return null
    const from = at + key.length + 3
    for (let i = from, deep = 0, said = false; i < text.length; i++) {
      const c = text[i]
      if (said) c === '\\' ? i++ : c === '"' && (said = false)
      else if (c === '"') said = true
      else if (c === '[' || c === '{') deep++
      else if ((c === ']' || c === '}') && !--deep) {
        try {
          return JSON.parse(text.slice(from, i + 1))
        } catch {
          return null
        }
      }
    }
    return null
  }
  /** It wants to know first that this is no robot. Then nothing is read. */
  const refused = () => /"playabilityStatus":\{"status":"LOGIN_REQUIRED"/.test([...document.scripts].map(s => s.textContent).find(t => t.includes('"playabilityStatus"')) || '')
  async function youtube(id) {
    // The page goes from video to video without loading again, and then its first script is about another one.
    const about = t => t.includes('"captionTracks"') && t.includes(`"videoId":"${id}"`)
    const text = [...document.scripts].map(s => s.textContent).find(about) || (await get(location.href))
    if (!about(text)) return []
    return (after(text, 'captionTracks') || []).filter(t => typeof t.baseUrl === 'string').map(t => ({
      lang: String(t.languageCode || ''), label: String(t.name?.simpleText || t.name?.runs?.[0]?.text || t.languageCode || ''), made: t.kind === 'asr',
      cues: async () => {
        const u = new URL(t.baseUrl, location.href)
        if (u.origin !== location.origin) return []
        u.searchParams.set('fmt', 'vtt')
        return cues(await get(u.href))
      },
    }))
  }
  const SEGMENT = 'transcript-segment-view-model, ytd-transcript-segment-renderer'
  /** The transcript YouTube shows to whoever presses its button. Closed again if it was closed. */
  async function shown() {
    const segments = () => [...document.querySelectorAll(SEGMENT)]
    let opened = null
    if (!segments().length) {
      opened = document.querySelector('ytd-video-description-transcript-section-renderer button')
      opened?.click()
      for (let i = 0; opened && i < 60 && !segments().length; i++) await wait(100)
    }
    const all = segments().map(s => {
      const said = [...s.querySelectorAll('*')].filter(e => !e.childElementCount && e.textContent.trim()).map(e => e.textContent.trim())
      const i = said.findIndex(t => /^(\d+:)?\d{1,2}:\d{2}$/.test(t))
      if (i < 0) return null
      // The time stands there twice, once in words for who can't see: "1 minute, 7 seconds".
      const digits = t => String((t.match(/\d+/g) || []).map(Number).filter(Boolean))
      return { at: time(said[i]), text: said.slice(i + (digits(said[i + 1] || '') === digits(said[i]) && said.length > i + 2 ? 2 : 1)).join(' ') }
    }).filter(Boolean)
    if (opened) segments()[0]?.closest('ytd-engagement-panel-section-list-renderer')?.querySelector('#visibility-button button')?.click()
    return all.map((c, i) => ({ ...c, end: all[i + 1]?.at ?? c.at + 5 }))
  }
  /** A stream names its caption files in the list it begins with. */
  async function stream() {
    const lists = [...new Set(performance.getEntriesByType('resource').map(e => e.name).filter(n => /\.m3u8(\?|$)/.test(n)))].slice(0, 6)
    const quoted = (l, k) => l.match(new RegExp(`[:,]${k}="([^"]*)"`))?.[1]
    const found = await Promise.all(lists.map(async list => (await get(list)).split('\n').filter(l => /^#EXT-X-MEDIA:.*TYPE=SUBTITLES/.test(l) && quoted(l, 'URI')).map(l => ({
      lang: quoted(l, 'LANGUAGE') || '', label: quoted(l, 'NAME') || quoted(l, 'LANGUAGE') || '', first: /DEFAULT=YES/.test(l),
      cues: async () => {
        const at = new URL(quoted(l, 'URI'), list).href
        const parts = (await get(at)).split(/\r?\n/).filter(p => p && !p.startsWith('#')).slice(0, 3000)
        const texts = []
        // A few at a time: a long talk can have a thousand small files.
        for (let i = 0; i < parts.length; i += 8) texts.push(...(await Promise.all(parts.slice(i, i + 8).map(p => get(new URL(p, at).href)))))
        // The same line may stand at the end of one file and at the start of the next.
        const seen = new Set()
        return texts.flatMap(cues).filter(c => !seen.has(c.at + c.text) && seen.add(c.at + c.text))
      },
    }))))
    return found.find(f => f.length) || []
  }
  const SPOKEN = /^(captions|subtitles)$/
  function named(v) {
    return [...v.querySelectorAll('track')].filter(t => SPOKEN.test(t.kind || 'subtitles') && /^(https?|blob):/.test(t.src)).map(t => ({
      lang: t.srclang || '', label: t.label || t.srclang || '', first: t.default, now: t.track?.mode === 'showing', cues: async () => cues(await get(t.src)),
    }))
  }
  /** What the player has put there itself. It may only have what was played so far. */
  function held(v) {
    return [...(v.textTracks || [])].filter(t => SPOKEN.test(t.kind)).map(t => ({
      lang: t.language || '', label: t.label || t.language || '', now: t.mode === 'showing', partly: true,
      cues: async () => {
        const was = t.mode
        if (was === 'disabled') t.mode = 'hidden'
        for (let i = 0; i < 15 && !t.cues?.length; i++) await wait(100)
        const all = [...(t.cues || [])].map(c => ({ at: c.startTime, end: c.endTime, text: plain(c.text || '') }))
        if (was === 'disabled' && t.mode === 'hidden') t.mode = was
        return all
      },
    }))
  }

  const says = () => !!document.querySelector('meta[property="og:type"][content^="video"]')
  let asked = null // the video whose captions he has
  const short = l => l.toLowerCase().split('-')[0]
  /** { rows, langs, lang, … }, or `why` there is none: "none" (no video), "late" (the page says it
   *  has one, and it isn't there yet), "early" (the player hasn't loaded anything), "bare" (no captions), "failed" (they did not load),
   *  "refused" (the site asks for a sign-in). `patience` is how long a player may take to come, in milliseconds. */
  async function captions(lang, patience = 0) {
    const main = says()
    const id = tube()
    const until = Date.now() + patience
    while (main && !best() && Date.now() < until) await wait(100)
    const v = best()
    if (!v && !id) return { why: main ? 'late' : 'none', main }
    if (id && refused()) return { why: 'refused', title: document.title, url: location.href }
    asked = v || null
    const about = { main: main || !!id, title: document.title, url: location.href, duration: v?.duration > 0 && isFinite(v.duration) ? v.duration : 0, at: v?.currentTime || 0 }
    const own = id ? await youtube(id) : []
    let found
    // The names of the captions come a moment after the player.
    while (!(found = [...own, ...(v ? named(v) : []), ...(await stream()), ...(v ? held(v) : [])]).length && Date.now() < until) await wait(200)
    const name = t => t.lang + (t.made ? ':made' : '')
    const langs = [...new Map(found.map(t => [name(t), { id: name(t), label: (t.label || t.lang || 'Captions') + (t.made && !/auto/i.test(t.label) ? ' (by a machine)' : '') }])).values()]
    const mine = short(navigator.language || 'en')
    const rank = t => (name(t) === lang ? 100 : 0) + (t.now ? 32 : 0) + (t.first ? 16 : 0) + (short(t.lang) === mine ? 8 : 0) + (short(t.lang) === short(document.documentElement?.lang || '') ? 4 : 0) + (t.made ? 0 : 2) - (t.partly ? 1 : 0)
    for (const t of found.map(t => [rank(t), t]).sort((a, b) => b[0] - a[0]).map(x => x[1]).slice(0, 4)) {
      const got = rows(await t.cues())
      // A list that is about another video on the page.
      if (!got.length || (about.duration && got[0].at > about.duration + 30)) continue
      const last = got.at(-1).end
      return { ...about, duration: about.duration || last, langs, lang: name(t), rows: got, partly: !!t.partly && about.duration > 0 && last < about.duration * 0.9 && last }
    }
    const read = id ? rows(await shown()) : []
    if (read.length) return { ...about, duration: about.duration || read.at(-1).end, langs: [], lang: '', rows: read }
    return { ...about, why: found.length ? 'failed' : v?.readyState === 0 ? 'early' : 'bare' }
  }
  /** Whether it is worth asking in this document, at once. */
  const look = () => {
    const v = best()
    return v || tube() || says() ? { worth: v ? worth(v) : 0, wide: (v?.clientWidth || 0) >= 200 } : null
  }

  // ---- the player, for our own panel
  globalThis.chrome?.runtime?.onConnect?.addListener(port => {
    if (port.name !== 'reel' || port.sender?.id !== chrome.runtime.id || !port.sender.url?.startsWith(chrome.runtime.getURL('task.html'))) return
    const v = asked || best()
    if (!v) return port.disconnect()
    const [url, over] = [location.href, new AbortController()]
    let parts = null // those that are played alone, with the rest left out
    let i = 0
    let to = -1 // where we have moved it
    let timer = 0
    // While YouTube shows an advertisement, this is the player of that.
    const other = () => !!document.querySelector('.ad-showing')
    const say = more => port.postMessage({ at: v.currentTime, playing: !v.paused, ad: other(), part: parts ? i : -1, ...more })
    const end = () => (clearTimeout(timer), (parts = null))
    async function move(t) {
      v._calm = true // he asked for it in the panel, so it isn't a film that starts by itself: see calm-page.js
      v.currentTime = to = t
      try {
        await v.play()
      } catch (e) {
        // Anything else is a pause that came in between.
        if (e.name === 'NotAllowedError') say({ blocked: true })
      }
    }
    function along() {
      if (location.href !== url && tube() !== new URL(url).searchParams.get('v')) return say({ gone: true }), port.disconnect(), over.abort()
      clearTimeout(timer)
      if (parts && !v.paused && !v.seeking && !other()) {
        const left = parts[i][1] - v.currentTime
        if (left <= 0.03) {
          if (++i < parts.length) return void move(parts[i][0])
          end()
          v.pause()
          return say({ done: true })
        }
        if (left < 0.6) timer = setTimeout(along, (left * 1000) / (v.playbackRate || 1))
      }
      say()
    }
    for (const type of ['timeupdate', 'play', 'pause', 'seeked', 'emptied']) v.addEventListener(type, along, { signal: over.signal })
    // He took it somewhere else himself, so all of it plays again.
    v.addEventListener('seeking', () => parts && Math.abs(v.currentTime - to) > 1 && end(), { signal: over.signal })
    port.onDisconnect.addListener(() => (end(), over.abort()))
    port.onMessage.addListener(m => {
      if (other()) return say({ ad: true })
      end()
      if (m.parts?.length) {
        parts = m.parts
        i = 0
        move(parts[0][0])
      } else if (typeof m.to === 'number') move(m.to)
      else say()
    })
    say()
  })

  return { captions, look, says, cues, rows }
})()
