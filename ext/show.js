export async function controls({ origin, record, step, value }) {
  // This same function runs in isolated worlds in both browsers. Never use
  // page-supplied selectors, ordinals, field values or keystrokes to find a control.
  const selector = 'button,a[href],input,select,textarea,[role=button],[role=gridcell]'
  const clean = s => s?.replace(/\s+/g, ' ').trim() || ''
  const privateField = /pass|secret|token|code|verification|auth|otp|cvc|cvv|cc-|card|pin|security|recovery|2fa|mfa/i
  const unsafe = () => location.origin !== origin || !!document.querySelector('input[type=password],input[autocomplete*=one-time-code i],input[autocomplete*=password i],input[autocomplete^="cc-" i]')
  function describe(e) {
    const field = e.matches('input,textarea,select') && !e.matches('[type=submit],[type=button],[type=checkbox],[type=radio]')
    const label = clean(e.getAttribute('aria-label') || e.labels?.[0]?.innerText || (!field && e.innerText) || e.placeholder || e.name || e.id)
    if (field && privateField.test([e.name, e.id, e.autocomplete, e.placeholder, label].join(' '))) return
    const kind = e.matches('a[href]') ? 'link' : e.type === 'submit' && e.form ? 'submit' :
      !field ? 'click' : e.matches('select') ? 'select' : e.matches('textarea,[type=search],[type=tel]') ? 'text' : e.type
    const row = clean(e.closest('tr')?.cells[0]?.innerText)
    if (!/^(click|submit|link|number|date|text|email|select|file)$/.test(kind) || !label || label.length > 80 || row.length > 80 ||
        /\d{4,}/.test(label + ' ' + row) || e.matches(':disabled,[aria-disabled=true]') || !e.checkVisibility({ visibilityProperty: true, opacityProperty: true })) return
    return { kind, label, row }
  }
  if (unsafe()) return { error: 'Choose a page without passwords or codes.' }
  if (record) {
    const connect = port => {
      if (port.name !== record) return
      chrome.runtime.onConnect.removeListener(connect)
      const controller = new AbortController()
      port.onDisconnect.addListener(() => controller.abort())
      let last
      const hear = event => {
        if (!event.isTrusted || !(event.target instanceof Element)) return
        const e = event.target.closest(selector)
        if (!e && event.type === 'click') return
        if (!e || event.target.isContentEditable) {
          controller.abort()
          return port.postMessage({ error: 'Recording discarded. This editor is not supported.' })
        }
        const control = describe(e)
        const button = e.matches('button,a,input:is([type=submit],[type=button],[type=checkbox],[type=radio]),[role=button],[role=gridcell]')
        if ((event.type === 'click') !== button || !button && e === last) return
        if (unsafe() || !control) {
          controller.abort()
          return port.postMessage({ error: 'Recording discarded. A field was private, unnamed or unsupported.' })
        }
        last = button ? null : e
        port.postMessage(control)
      }
      for (const name of ['click','input','change']) addEventListener(name, hear, { capture: true, signal: controller.signal })
      port.postMessage({ ready: true })
    }
    chrome.runtime.onConnect.addListener(connect)
    setTimeout(() => chrome.runtime.onConnect.removeListener(connect), 5000)
    return {}
  }

  // Wait on the document, not a guessed delay between steps.
  const find = pinned => {
    const choices = [...document.querySelectorAll(selector)].map(e => [e, describe(e)])
      .filter(([, s]) => s && s.kind === step.kind && s.row === step.row)
    const same = choices.filter(([, s]) => s.label === step.label)
    if (same.length > 1) return { error: 'More than one control matches. Nothing was pressed.' }
    if (!same.length) return { missing: choices.slice(0, 20).map(([, s]) => s.label) }
    const e = same[0][0]
    if (step.input) {
      if (e.readOnly) return { error: 'This field is now read-only.' }
      if (step.kind === 'file') {
        const files = new DataTransfer()
        files.items.add(new File([Uint8Array.fromBase64(value.data)], value.name))
        e.files = files.files
      } else {
        if (step.kind === 'select') {
          const options = [...e.options].filter(o => !o.disabled && clean(o.label) === value)
          if (options.length !== 1) return { error: 'Use the exact name of one available option.' }
          e.selectedIndex = options[0].index
        } else e.value = String(value)
        if (!e.validity.valid || (step.kind !== 'select' && e.value !== String(value))) return { error: 'The page refused this value.' }
      }
      e.dispatchEvent(new Event('input', { bubbles: true }))
      e.dispatchEvent(new Event('change', { bubbles: true }))
      return { filled: true, file: step.kind === 'file' ? [location.href, e.form?.action, e.name] : null }
    }
    e.scrollIntoView({ block: 'center', behavior: 'instant' })
    const r = e.getBoundingClientRect(), x = r.x + r.width / 2, y = r.y + r.height / 2
    if (!e.contains(document.elementFromPoint(x, y))) return { error: 'Something covers this control.' }
    if (pinned) return pinned.e === e && pinned.x === x && pinned.y === y
    globalThis.checkShow = () => !unsafe() && find({ e, x, y }) === true
    return { x, y }
  }
  return new Promise(resolve => {
    const end = performance.now() + 3000
    const check = () => {
      if (unsafe()) return resolve({ error: 'The page changed or asks for a secret.' })
      const got = find()
      if (!got.missing || performance.now() >= end) return resolve(got)
      setTimeout(check, 80)
    }
    check()
  })
}
