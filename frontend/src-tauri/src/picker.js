// oxlint-disable-next-line no-unused-vars
function pickRegion(action, id) {
  const key = Symbol.for('lite.browser.region')
  const previous = window[key]
  if (action !== 'start') {
    if (previous?.id !== id) return { state: 'idle' }
    if (action === 'clear') previous.clear()
    if (action === 'parent') previous.expand()
    return window[key]?.status() ?? { state: 'idle' }
  }
  previous?.clear()
  const frame = document.createElement('div')
  frame.style.cssText = 'position:fixed;pointer-events:none;z-index:2147483647;box-sizing:border-box;border:2px solid #079669;background:#10b98120;border-radius:4px'
  document.documentElement.append(frame)
  const controller = new AbortController()
  const options = { capture: true, signal: controller.signal }
  let current
  let selected = false
  function draw() {
    if (!current?.isConnected) return
    const { left, top, width, height } = current.getBoundingClientRect()
    Object.assign(frame.style, { left: `${left}px`, top: `${top}px`, width: `${width}px`, height: `${height}px` })
  }
  function clear() {
    controller.abort()
    frame.remove()
    delete window[key]
  }
  function hover(event) {
    if (selected) return
    const el = event.target.closest('li,h1,h2,h3,h4,p,tr,section,article,ul,ol,main,div,body')
    if (el && el !== frame) current = el
    draw()
  }
  window.addEventListener('pointermove', hover, options)
  for (const type of ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click', 'auxclick']) {
    window.addEventListener(type, event => {
      if (selected) return
      event.preventDefault()
      event.stopImmediatePropagation()
      hover(event)
      if (type === 'click' && current) selected = true
    }, options)
  }
  window.addEventListener('keydown', event => {
    if (event.key === 'Escape') {
      event.preventDefault()
      event.stopImmediatePropagation()
      clear()
    }
  }, options)
  window.addEventListener('scroll', draw, options)
  window.addEventListener('resize', draw, options)
  window.addEventListener('pagehide', clear, options)
  window[key] = {
    id, clear,
    get element() { return selected ? current : null },
    expand() {
      if (selected && current !== document.body && current.parentElement) {
        current = current.parentElement
        draw()
      }
    },
    status() {
      if (!selected) return { state: 'picking' }
      if (!current.isConnected) {
        clear()
        return { state: 'idle' }
      }
      draw()
      return { state: 'selected', tag: current.localName, parent: current !== document.body }
    },
  }
  return window[key].status()
}
