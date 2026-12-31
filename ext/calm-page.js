// Takes what lies over a page out of the way: cookie banners, newsletter boxes, "open in app", headers that eat the page, films that
// start by themselves, a page that no longer scrolls. It runs from the first moment, in a world of its own, in his Chrome and in the
// agents' browser. It hides, and never presses "accept". Only with `no`, which agents don't get, it presses the button that says no.
// Left alone: what he opened himself, sign-ins, and a request to pay for reading.
globalThis.calm = ({ no = false, sheets = true } = {}) => {
  const TOP = window === window.top
  if (!TOP && !no) return
  // The common ones by name, so they are never seen. Everything else is known by where it lies and what it says.
  const KNOWN = `#onetrust-consent-sdk,#CybotCookiebotDialog,#CybotCookiebotDialogBodyUnderlay,#didomi-host,#didomi-popup,[id^="sp_message_container_"],
#usercentrics-root,#usercentrics-cmp-ui,.qc-cmp2-container,.qc-cmp-cleanslate,#cmpbox,#cmpbox2,#cmpwrapper,#truste-consent-track,#consent_blackbar,.truste_overlay,.truste_box_overlay,
#iubenda-cs-banner,.fc-consent-root,#cookiescript_injected,#cookiescript_injected_wrapper,.cky-consent-container,.cky-overlay,#cookie-law-info-bar,.cli-popupbar-overlay,
#cmplz-cookiebanner-container,.cc-window.cc-banner,.cc-window.cc-floating,#cookie-notice,#BorlabsCookieBox,.klaro .cookie-notice,.klaro .cookie-modal,#cc-main,#cc--main,.osano-cm-window,
#ketch-consent-overlay,#ketch-banner,#axeptio_overlay,#tarteaucitronRoot,#gdpr-consent-tool-wrapper,#ccc,.evidon-banner,#_evidon_banner,#transcend-consent-manager,#coiOverlay,
#shopify-pc__banner,#hs-eu-cookie-confirmation,#moove_gdpr_cookie_info_bar,#ch2-container,#trustarc-banner-overlay,.termly-styles-root,.govuk-cookie-banner,ikea-cookie-consent,#fides-overlay,ytd-consent-bump-v2-lightbox,#onesignal-slidedown-container,#credential_picker_container`
  const ADS = `ins.adsbygoogle,[id^="google_ads_iframe"],[id^="div-gpt-ad"],[id^="taboola-"],.OUTBRAIN,.trc_related_container,[data-ad-slot],[data-testid="ad-banner"],
.ad-banner,.ad-slot,.ad-unit,.ad-container,.ad-wrapper,.adsbox,.sponsored-ad,.promo-banner,iframe[src*="doubleclick.net"],iframe[src*="googlesyndication.com"]`
  const COOKIE = /cookie|consent|gdpr|einwilligung|traceurs/i
  const PRIVACY = /datenschutz|tracking|vie privée|privacidad|privacy/i // also said where he signs in or pays
  const SETTINGS = /^((manage|your|my|change|customi[sz]e|do not sell).{0,20} )?(cookies?|consent|privacy)( (consent|settings|preferences|choices|options|manager|center|centre))*$|cookie.{0,3}(einstell|präfer|instelling)|datenschutz-?einstell|privatsphäre|(gérer|paramètres|paramétrer).{0,12}(cookies|traceurs)|(configurar|configuración|impostazioni|preferenze).{0,12}cookies?/i
  const NO = /^(reject|decline|refuse|deny|disagree|no,? thanks|i (do not|don.t) (accept|agree)|(use |allow |accept )?(only )?(strictly )?(necessary|essential|required)( cookies)?( only)?|continue without (accepting|agreeing|consent)|(alle(s)? )?ablehnen|nur (notwendige|erforderliche|essenzielle)|(tout |je )?refuse[rz]?|continuer sans accepter|rechazar|rifiuta|continua senza accettare|weiger(en)?|alleen (noodzakelijk|functioneel)|avvisa|neka|afvis|odrzuć|recusar)( (all|alle|alles|tout|todo|todas|tutto|tutti|alla|wszystkie|tudo|optional|non-essential|additional|unnecessary))?( (cookies?|purposes))?( (akzeptieren|zulassen|toestaan|zwecke))?$/i
  const ANSWER = /^(close|dismiss|schließen|fermer|cerrar|chiudi|sluiten)\b|^(ok|okay|it.s okay|got it|close|i understand|no,? thanks|continue|verstanden|d'accord|j'ai compris|akkoord)$|accept|agree|allow|consent|manage|settings|preferences|options|akzept|zustimm|einverstanden|ablehn|einstell|refuser|paramétr|aceptar|configur|accett|rifiut|accepteer|weiger|godkänn|accepterer/i
  const LETTER = /newsletter|subscribe|sign up|signup|join (our|the|us)|mailing list|get .{0,30}(% off|discount|updates|inbox)|abonnier|anmelden und|inscri|suscríb|iscriviti|schrijf je in|notifications|benachrichtigung/i
  const APP = /(open|continue|view|better|use|get|download|try|install).{0,20}\bapp\b|in der app (öffnen|lesen)|app (öffnen|laden)|(ouvrir|télécharger).{0,20}\bapp/i
  // He may owe something here, or be signing in. That is his to settle.
  const HIS = /(continue|keep|finish) reading|already (a subscriber|have an account)|to read (this|the)|log ?in|sign in|weiterlesen|jetzt abonnieren|déjà abonné|se connecter|einloggen|iniciar sesión|pay ?wall|checkout|\bcart\b|warenkorb/i

  const BLOCKER = /ad ?-?block|werbeblocker|adblocker|bloqueur de pub|bloqueador de anuncios|(allow|enable) ads/i
  const AD = /(^|[\s_-])(ads?|advert\w*|sponsored)([\s_-]|\d|$)|(^|[\s_-])ad(slot|wrap|contain|unit|banner|place)/i

  let on = true
  let pressed = -1e9 // when he last pressed something
  let answered = 0
  let sheet
  const found = new Map() // element → what it was
  const seen = new WeakMap() // element → whether he opened it
  const undo = []
  // On the element itself: strict pages allow it, and no rule of the page is stronger.
  const free = (e, k, v) => {
    const [was, how] = [e.style.getPropertyValue(k), e.style.getPropertyPriority(k)]
    e.style.setProperty(k, v, 'important')
    undo.unshift(() => e.style.setProperty(k, was, how))
  }
  const HOW = { gone: ['display', 'none'], flow: ['position', 'relative'], away: ['position', 'absolute'], clear: ['filter', 'none'] }
  const mark = (e, how, what) => {
    const [k, v] = HOW[how]
    if (e.getAttribute('data-calm') === how && e.style.getPropertyValue(k) === v) return
    e.setAttribute('data-calm', how)
    free(e, k, v)
    if (how === 'flow') free(e, 'top', 'auto')
    found.set(e, what)
  }
  const words = e => {
    let t = (e.innerText || e.textContent || '').slice(0, 6000)
    for (const x of [e, ...e.querySelectorAll('*')].slice(0, 400)) if (x.shadowRoot) t += ' ' + [...x.shadowRoot.children].filter(c => c.tagName !== 'STYLE').map(c => c.textContent).join(' ').slice(0, 6000)
    return t.replace(/\s+/g, ' ').trim()
  }
  const inside = (e, css) => [e, ...e.querySelectorAll('*')].flatMap(x => [...(x === e || x.shadowRoot ? (x.shadowRoot || x).querySelectorAll(css) : [])])
  const buttons = e => inside(e, 'button,[role=button],a,input[type=button],input[type=submit]')
  const says = b => (b.innerText || b.value || b.title || b.getAttribute('aria-label') || b.textContent || '').replace(/\s+/g, ' ').trim()

  /** Says no, where he asked for that. Its handlers may come later than the button, so a few times. */
  function refuse(box) {
    if (!no || answered > 3 || !box.isConnected) return
    const b = buttons(box).find(b => NO.test(says(b)) || NO.test(b.title || ''))
    if (!b) return
    answered++
    b.click()
  }
  /** What a box over the page is, or nothing when it is to stay. */
  function kind(box, area, top) {
    const text = words(box)
    const name = `${box.tagName} ${box.getAttribute('class')} ${box.id}`
    // Closed to us, but it says what it is.
    if (!text && !box.childElementCount && COOKIE.test(name)) return 'cookie banner'
    // The veil that a banner leaves behind.
    if (!text && area > 0.8 && !box.querySelector('*') && [...found.values()].includes('cookie banner') && !seen.get(box)) return 'veil'
    const frame = [box, ...box.querySelectorAll('iframe')].find(f => f.tagName === 'IFRAME' && /consent|\bcmp\b|gdpr|cookie|privacy/i.test(f.src.split(/[?#]/)[0] + ' ' + f.title + ' ' + f.id))
    if (box.querySelector('main,article,video') || box.matches('main,article') || text.length > 5000) return ''
    if (frame && text.length < 200) return 'cookie banner'
    const all = buttons(box).map(says)
    const asks = !box.matches('nav') && !box.querySelector('nav,input[type=email],input[type=password],input[type=tel],textarea') && (COOKIE.test(text) || PRIVACY.test(text) && !HIS.test(text) && !seen.get(box))
    if (asks && all.length < 80 && all.some(t => t.length < 60 && (ANSWER.test(t) || text.length < 1500 && area < 0.4 && /^[×✕✖x]?$/i.test(t)))) return 'cookie banner'
    if (seen.get(box) || box.querySelector('input[type=password],input[type=search]') || HIS.test(text)) return ''
    const head = box.matches('header,nav') || box.querySelector('nav,header')
    if (text.length < 1500 && LETTER.test(text) && (box.querySelector('input[type=email]') || all.length < 8 && area > 0.03 && !head && top > 100)) return 'newsletter box'
    if (text.length < 300 && APP.test(text) && all.length < 5 && area < 0.4 && !head) return '“open in app” bar'
    if (text.length < 40 && AD.test(name)) return 'ad'
    return ''
  }
  /** What lies over the page at a few places. Asking for the whole page's styles would cost more than the banner. */
  function over() {
    const boxes = new Set()
    const [w, h] = [innerWidth, innerHeight]
    for (const [x, y] of [[0.5, 0.5], [0.5, 0.01], [0.5, 0.99], [0.04, 0.96], [0.96, 0.96], [0.5, 0.8], [0.96, 0.04], [0.5, 0.25], [0.5, 0.38], [0.5, 0.65], [0.9, 0.75], [0.1, 0.75], [0.1, 0.45], [0.9, 0.45]]) {
      let outer = null
      for (let e = document.elementFromPoint(w * x, h * y); e && e !== document.body && e !== document.documentElement; e = e.parentElement) {
        const { position } = getComputedStyle(e)
        // A narrow one that is sticky is a column beside the text.
        if (position === 'fixed' || position === 'sticky' && e.offsetWidth > w * 0.6 || e.matches('dialog[open],[aria-modal=true]')) outer = e
      }
      if (outer) boxes.add(outer)
    }
    return boxes
  }
  function sweep() {
    if (!on || !document.body) return
    if (sheet && !document.adoptedStyleSheets.includes(sheet)) document.adoptedStyleSheets.push(sheet)
    if (!sheet) for (const e of document.querySelectorAll(ADS)) mark(e, 'gone', '')
    const known = [...document.querySelectorAll(KNOWN)]
    for (const e of known) if (!found.has(e) && (e.childElementCount || e.shadowRoot)) found.set(e, 'cookie banner')
    if (known.length) known.forEach(refuse)
    if (!sheet) for (const e of known) mark(e, 'gone', found.get(e) || 'cookie banner')
    // Under one box there may be another.
    for (let i = 0; i < 4; i++) {
      let more = false
      for (const box of over()) {
        const r = box.getBoundingClientRect()
        const area = r.width * r.height / innerWidth / innerHeight
        if (!seen.has(box)) seen.set(box, performance.now() - pressed < 2000)
        // The site won't go on without its ads. Fighting that breaks the page, so it gets them. In his Chrome that is kept for the site.
        if (area > 0.05 && BLOCKER.test(words(box))) {
          globalThis.chrome?.runtime?.sendMessage?.({ calm: 'ads' })
          return back()
        }
        const what = kind(box, area, r.top)
        if (what) {
          if (what === 'cookie banner') {
            // A page that is nothing but the question has to be answered.
            if (words(document.body).length - words(box).length < 200 && !document.querySelector('main,article')) continue
            refuse(box)
          }
          mark(box, 'gone', what)
          more = true
        } else if (scrollY > 200 && r.top <= 5 && r.height > innerHeight * 0.24 && r.height < innerHeight * 0.9 && r.width > innerWidth * 0.6 && !seen.get(box) && !box.matches('dialog,[aria-modal=true]')) mark(box, getComputedStyle(box).position === 'sticky' ? 'flow' : 'away', 'header over the page')
      }
      if (!more) break
    }
    if (document.readyState === 'complete') gaps()
    if (found.size) loosen()
  }
  /** Where an ad was to come, and none does. */
  function gaps() {
    for (const e of [...document.querySelectorAll('[class*=ad-],[class*=-ad],[class*=_ad],[class*=ads],[class*=adv],[class*=Ad],[id*=ad-],[id*=-ad],[id*=_ad],[id*=ads],[id*=adv]')].filter(e => AD.test(e.getAttribute('class') + ' ' + e.id)).slice(0, 200)) {
      if (e.hasAttribute('data-calm') || e.offsetHeight < 40 || e.contains(document.activeElement) && document.activeElement !== document.body) continue
      if (e.querySelector('img,video,canvas,iframe,input,button,h1,h2,h3,main,article') || words(e).length > 30) continue
      mark(e, 'gone', '')
      found.delete(e)
    }
  }
  /** What a banner did to the page behind it: no scrolling, greyed, closed to readers and to agents. */
  function loosen() {
    const open = e => {
      const r = e.getBoundingClientRect()
      return e.checkVisibility({ visibilityProperty: true, opacityProperty: true }) && e.ariaHidden !== 'true' && r.width * r.height > 10_000 && r.right > 0 && r.bottom > 0 && r.left < innerWidth && r.top < innerHeight
    }
    // Our own reading view holds the page still behind it.
    if (globalThis.__blMargin?.reader) return
    const [html, body] = [document.documentElement, document.body]
    if ([...document.querySelectorAll('dialog[open],[aria-modal=true]')].some(open)) return
    const [a, b] = [getComputedStyle(html), getComputedStyle(body)]
    const locked = /hidden|clip/.test(a.overflowY) || /hidden|clip/.test(b.overflowY) || b.position === 'fixed'
    if (locked && Math.max(body.scrollHeight, html.scrollHeight) > innerHeight * 1.2) {
      free(html, 'overflow-y', 'auto')
      free(body, 'overflow-y', 'visible')
      if (b.position === 'fixed') free(body, 'position', 'static')
    }
    for (const e of body.children) {
      if (e.matches('script,style,link,svg') || e.hasAttribute('data-calm')) continue
      const shut = ['inert', 'aria-hidden'].filter(k => e.hasAttribute(k) && e.getAttribute(k) !== 'false')
      if (shut.length && (e.querySelector('main,article,h1') || e.matches('main')) && e.checkVisibility()) for (const k of shut) {
        const v = e.getAttribute(k)
        e.removeAttribute(k)
        undo.push(() => e.setAttribute(k, v))
      }
      if (/blur/.test(getComputedStyle(e).filter)) mark(e, 'clear', ''), found.delete(e)
    }
  }

  /** All of it back, at once. */
  function back() {
    on = false
    if (sheet) document.adoptedStyleSheets = document.adoptedStyleSheets.filter(s => s !== sheet)
    document.querySelectorAll('[data-calm]').forEach(e => e.removeAttribute('data-calm'))
    undo.splice(0).forEach(f => f())
  }

  // In a frame there is only the question itself, and only where he wants it answered.
  const start = TOP ? () => sweep() : () => COOKIE.test(words(document.body || document.documentElement)) && buttons(document).length < 80 && refuse(document.body)
  if (TOP) {
    if (sheets) {
      sheet = new CSSStyleSheet()
      sheet.replaceSync(`:is(${KNOWN},${ADS}){display:none!important}`)
      document.adoptedStyleSheets.push(sheet)
    }
    const press = e => {
      if (!e.isTrusted) return
      pressed = performance.now()
      const b = e.target.closest?.('a,button,[role=button]')
      // He wants to see the cookie settings, so they have to come.
      if (b && says(b).length < 80 && SETTINGS.test(says(b))) back()
    }
    addEventListener('click', press, true)
    addEventListener('keydown', e => /^(Enter| )$/.test(e.key) && press(e), true)
    // Muted, with a sound track and an end: that is a film, not a moving picture. It stops once there is something to see, and gets
    // its buttons, so he can start it.
    // One that begins where he points is a preview he asked for.
    let [x, y] = [-1, -1]
    addEventListener('mouseover', e => ([x, y] = [e.clientX, e.clientY]), { passive: true, capture: true })
    addEventListener('play', ({ target: v }) => {
      const r = v.getBoundingClientRect()
      if (x > r.left && x < r.right && y > r.top && y < r.bottom) v._calm = true
    }, true)
    addEventListener('timeupdate', e => {
      const v = e.target
      if (!on || !(v instanceof HTMLVideoElement) || v._calm || !v.muted || v.loop || v.currentTime < 0.2 || !v.webkitAudioDecodedByteCount) return
      v._calm = true
      if (navigator.userActivation.isActive || performance.now() - pressed < 5000) return
      v.pause()
      if (!v.controls) v.controls = true, undo.push(() => (v.controls = false))
      found.set(v, 'film that started by itself')
    }, true)
  }
  let timer = 0
  let cost = 0
  const look = () => {
    const at = performance.now()
    start()
    cost = performance.now() - at
  }
  // Never more than a fiftieth of the time, however often a page changes.
  const soon = ms => (timer ||= setTimeout(() => (timer = 0, look()), Math.max(ms, cost * 50)))
  const watch = () => {
    look()
    // Such boxes come as a child of the body or beside it, and the page is locked by a class or a style of either.
    const changes = new MutationObserver(() => soon(250))
    for (const e of [document.documentElement, document.body]) changes.observe(e, { childList: true, attributes: true, attributeFilter: ['class', 'style'] })
  }
  document.body ? watch() : addEventListener('DOMContentLoaded', watch, { once: true })
  addEventListener('load', () => soon(50), { once: true })
  for (const s of [0.5, 1.5, 3, 6, 12, 25]) setTimeout(() => document.visibilityState === 'visible' && look(), s * 1000)
  if (TOP) addEventListener('scroll', () => soon(600), { passive: true })
  return { back, cost: () => cost, again: () => ((on = true), sweep()), found: () => [...found.values()].filter(w => w && w !== 'veil'), get on() { return on } }
}
