// Invoked by WebView2 with serialized arguments from browser.rs.
// oxlint-disable-next-line no-unused-vars
function operateBrowser({ op, expected, page, filled, scope, report, limit }) {
  const key = Symbol.for('lite.browser.targets')
  const normalize = (value) => value.replace(/[\s\u202a-\u202e\u2066-\u2069]+/gu, ' ').trim()
  const clean = (value) => normalize(value).slice(0, 96)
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
    if (op.part && page !== location.href) return { error: '请先读取当前网页提要。' }
    const region = scope && window[Symbol.for('lite.browser.region')]
    let root = scope ? region?.element : document.querySelector('main,[role=main],#b_results,div#search') || document.body
    if (scope && (region?.id !== scope || !root?.isConnected || !root.getClientRects().length)) {
      return { error: '网页选区已失效，请重新选取区域。' }
    }
    const noise = 'nav,footer,aside,[role=navigation],[role=banner],[aria-hidden=true],[hidden],.ad,.ads,.advertisement'
    const articles = []
    const urls = new Set()
    function collect(container) {
      for (const a of container.querySelectorAll('a[href]')) {
        const target = describe(a)
        if (target?.kind !== 'link' || target.label.length < 6 || a.closest(noise) ||
            a.username || a.password || a.origin + a.pathname + a.search === location.origin + location.pathname + location.search) continue
        const url = target.href.split('#')[0]
        if (urls.has(url)) continue
        urls.add(url)
        const card = !report && a.closest('li,article,[role=listitem]')
        const preview = card && container.contains(card) && card.querySelector('p,.summary,.description')
        articles.push({ title: target.label, url, preview: preview ? clean(preview.innerText) : '' })
      }
    }
    if (!scope && location.pathname !== '/search') {
      const article = root.querySelector('[itemprop=articleBody],.article-content,.article_content,.left_zw,article')
      if (article && root.querySelectorAll('article').length <= 1 && article.querySelectorAll('p').length >= 3) {
        root = article
      } else {
        let best = 1
        for (const list of root.querySelectorAll('ul,ol,[role=list],.news-list,.news_list,.content_list')) {
          if (list.closest(noise) || !list.getClientRects().length) continue
          const count = [...list.querySelectorAll('a[href]')].filter(a => clean(a.innerText).length >= 8).length
          if (count > best) {
            best = count
            root = list
          }
        }
        if (best > 1 || root.querySelectorAll('article').length >= 2) collect(root)
      }
    } else if (scope) {
      collect(root)
    }
    if (report) {
      if (!articles.length) collect(root)
      return { articles }
    }
    const newsList = articles.length >= 2
    const headings = 'h1,h2,h3,h4,[role=heading]'
    const blocks = new Set()
    const links = []
    const lines = []
    const elements = []
    const targets = []
    const labels = new Set()
    let remaining = 800
    function add(text) {
      if (!text || text.length + 1 > remaining) return false
      lines.push(text)
      remaining -= text.length + 1
      return true
    }
    function addTarget(el, headline = false) {
      if (targets.length >= 16 || el.getBoundingClientRect().bottom < 0) return
      const target = describe(el)
      if (!target || labels.has(target.label)) return
      if (add(`[${targets.length + 1}] ${target.kind} ${headline ? '标题：' : ''}${target.label}`)) {
        labels.add(target.label)
        elements.push(el)
        targets.push(target)
      }
    }
    if (!op.part && !scope) {
      add(`${clean(document.title)} · ${location.hostname.slice(0, 64)}`)
      if (newsList) add('独立新闻标题（仅有标题，未读正文；每条对应一个编号）')
      for (const el of document.querySelectorAll('input,textarea')) {
        addTarget(el)
        if (targets.length >= 3) break
      }
      for (const el of document.querySelectorAll('button,[role=button]')) {
        if (!el.closest(noise)) addTarget(el)
        if (remaining < 560 || targets.length >= 5) break
      }
    }
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT)
    const seen = new Set()
    let size = 0
    while (walker.nextNode()) {
      const node = walker.currentNode
      if (!node.data.trim()) continue
      const parent = node.parentElement
      const group = parent.closest(`${headings},p,a[href],pre,blockquote,tr`)
      const el = group && root.contains(group) ? group : parent
      if (seen.has(el) || parent.closest('script,style,noscript,button,textarea,select,[hidden],[aria-hidden=true]') ||
          (!scope && parent.closest(noise))) continue
      if (!el.getClientRects().length || getComputedStyle(el).visibility !== 'visible') continue
      if (!scope && !op.part && el.getBoundingClientRect().bottom < 0) continue
      const grouped = el.matches(`${headings},p,a[href],pre,blockquote,tr`)
      if (grouped) seen.add(el)
      const text = normalize((grouped ? el.innerText : node.data).slice(0, 64000))
      if (!text || blocks.has(text)) continue
      blocks.add(text)
      size += text.length
      if (scope && !op.part) {
        if (el.matches(headings) || (el.matches('a[href]') && text.length >= 8)) {
          add(`标题：${clean(text)}`)
          labels.add(clean(text))
        }
      } else if (!op.part) {
        const link = el.closest('a[href]') || el.querySelector('a[href]')
        if (el.closest(headings) || link && text.length >= 10) {
          if (link) addTarget(link, newsList)
          if (!labels.has(clean(text))) add(newsList ? `标题：${clean(text)}` : clean(text))
        } else if (link) links.push(link)
      }
      if (blocks.size >= 500 || size >= 64000) break
    }
    if (op.part) {
      const text = Array.from([...blocks].join('\n'))
      const chunkSize = limit - 40
      const count = Math.ceil(text.length / chunkSize)
      if (op.part > count) return { error: `正文共 ${count} 段，没有第 ${op.part} 段。` }
      return { result: `正文 ${op.part}/${count}\n${text.slice((op.part - 1) * chunkSize, op.part * chunkSize).join('')}` }
    }
    if (scope) {
      if (!blocks.size) return { error: '未提取到可读文字，请扩大选区或重新选择。' }
      const headlines = lines.length >= 3
      for (const text of blocks) {
        if (labels.has(clean(text)) || (headlines && text.length < 16)) continue
        if (remaining < 12) break
        add(text.slice(0, Math.min(240, remaining - 1)))
      }
      return { page: location.href, result: lines.join('\n'), targets: [], articles }
    }
    if (!newsList || !targets.some(t => t.kind === 'link')) {
      for (const link of links) {
        if (remaining < 260) break
        addTarget(link)
      }
      for (const text of blocks) {
        if (remaining < 12) break
        if (labels.has(clean(text)) || lines.includes(clean(text))) continue
        add(text.slice(0, Math.min(180, remaining - 1)))
      }
    }
    window[key] = elements
    return { page: location.href, result: lines.join('\n'), targets, articles }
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
