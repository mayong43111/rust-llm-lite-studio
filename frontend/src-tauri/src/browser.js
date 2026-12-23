// Invoked by WebView2 with serialized arguments from browser.rs.
// oxlint-disable-next-line no-unused-vars
function operateBrowser({ op, expected, page, filled }) {
  const key = Symbol.for('lite.browser.targets')
  const clean = (value) => value.replace(/[\s\u202a-\u202e\u2066-\u2069]+/gu, ' ').trim().slice(0, 96)
  function describe(el) {
    if (!el?.isConnected || !el.getClientRects().length || el.matches(':disabled,[aria-disabled=true], [inert] *') ||
        el.parentElement?.closest('button,[role=button],a[href]') ||
        getComputedStyle(el).visibility !== 'visible') return null
    let kind = 'button'
    let href = ''
    if (el instanceof HTMLAnchorElement && el.href && el.getAttribute('role') !== 'button') {
      if (!/^https?:$/.test(el.protocol) || el.download || el.href.length > 512) return null
      kind = 'link'
      href = el.href
    } else if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
      if (['submit', 'image', 'button'].includes(el.type)) {
        if (el.type !== 'button' && el.form) kind = 'submit'
      } else if (['text', 'search', 'textarea'].includes(el.type) && !el.readOnly &&
          !/password|one-time-code|cc-|密码|验证码|口令|密钥|token|secret/i.test(
            [el.autocomplete, el.name, el.id, el.placeholder, el.ariaLabel, el.labels?.[0]?.innerText].join(' '))) {
        kind = 'input'
        if (el.form) {
          const action = new URL(el.form.action, location.href)
          href = action.origin + action.pathname
        }
      } else return null
    } else if (el instanceof HTMLButtonElement && el.form && el.type === 'submit') kind = 'submit'
    const label = clean(el.getAttribute('aria-label') || el.labels?.[0]?.innerText ||
      (el instanceof HTMLInputElement && kind !== 'input' ? el.value : '') ||
      (kind === 'input' ? el.placeholder : el.innerText) || el.title || el.name || el.id || kind)
    return { kind, label, href }
  }
  if (op.action === 'read') {
    const elements = []
    const targets = []
    for (const el of document.querySelectorAll('a[href],button,input,textarea,[role=button]')) {
      if (el.getBoundingClientRect().bottom < 0) continue
      const target = describe(el)
      if (!target) continue
      if (target.kind === 'input') {
        elements.unshift(el)
        targets.unshift(target)
      } else {
        elements.push(el)
        targets.push(target)
      }
      if (targets.length === 50) break
    }
    window[key] = elements
    const start = document.caretPositionFromPoint?.(innerWidth / 2, 1)
    const section = scrollY && start?.offsetNode.parentElement?.closest('article,section,p,li,div')
    const body = (document.body?.innerText || '').replace(/\s+/g, ' ')
    const offset = section ? Math.max(0, body.indexOf(clean(section.innerText))) : 0
    const limit = location.pathname === '/search' ? 1600 : 4000
    return { page: location.href, result: `${document.title.slice(0, 160)}\n${location.origin}${location.pathname}\n${body.slice(offset, offset + limit)}`, targets }
  }
  if (op.action === 'scroll') {
    window.scrollBy({ top: op.pixels, behavior: 'instant' })
    return { result: `滚动位置：${window.scrollY}` }
  }
  const el = window[key]?.[op.id - 1]
  const current = describe(el)
  // Search pages can update the query string in place after the input is focused.
  const previous = new URL(page)
  if (page !== location.href && (current?.kind !== 'input' || previous.origin !== location.origin ||
      previous.pathname !== location.pathname)) return { error: '网页地址已变化，请重新读取并确认。' }
  if (!current || current.kind !== expected.kind) return { error: '网页元素已失效，请重新读取并确认。' }
  if (current.label !== expected.label || current.href !== expected.href) return { error: '目标名称或链接已变化，请重新读取并确认。' }
  if (op.action === 'fill' && current.kind === 'input') {
    el.focus()
    const prototype = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype
    Object.getOwnPropertyDescriptor(prototype, 'value').set.call(el, op.text)
    el.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertText', data: op.text }))
    if (el.value !== op.text) return { error: '网页未接受填写内容，请检查输入框。' }
    return { result: '已填写，未按回车。' }
  }
  if (op.action === 'enter' && current.kind === 'input') {
    el.focus()
    if (document.activeElement !== el || (filled !== null && el.value !== filled)) {
      return { error: '输入内容或焦点已变化，未按回车。' }
    }
    return { result: '输入框已就绪。', page: location.href }
  }
  if (op.action === 'click' && current.kind !== 'input') {
    if (current.kind === 'link' && el.target === '_blank') location.assign(current.href)
    else el.click()
    return { result: '已点击，请重新读取网页确认结果。' }
  }
  return { error: '该元素不支持此操作。' }
}
