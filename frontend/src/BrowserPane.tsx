import { useLayoutEffect, useRef, useState } from 'react'
import { ArrowLeft, ArrowRight, ArrowRightCircle, ArrowUp, MousePointerSquareDashed, RefreshCw, X } from 'lucide-react'
import { layoutBrowser, navigateBrowser, type RegionStatus } from './backend'

type BrowserProps = {
  visible: boolean
  collapsed: boolean
  close: () => void
  region: RegionStatus | null
  changeRegion: (action: 'start' | 'parent' | 'clear') => void
  busy: boolean
  reportUrl: string
  clearReportUrl: (value: string) => void
}

export function BrowserPane({ visible, collapsed, close, region, changeRegion, busy, reportUrl, clearReportUrl }: BrowserProps) {
  const surface = useRef<HTMLDivElement>(null)
  const [width, setWidth] = useState<number>()
  const [address, setAddress] = useState('')
  const [error, setError] = useState('')
  const [ready, setReady] = useState(false)
  const queue = useRef(Promise.resolve())
  const initialized = useRef(false)

  useLayoutEffect(() => {
    const node = surface.current
    if (!node || (!visible && !initialized.current)) return
    initialized.current = true
    let disposed = false
    const sync = () => {
      queue.current = queue.current.then(async () => {
        if (disposed) return
        const rect = visible ? node.getBoundingClientRect() : null
        await layoutBrowser(rect, (url) => setAddress(url === 'about:blank' ? '' : url))
        if (!disposed) setReady(visible)
      }).catch((e) => { setError(String(e)); setReady(false) })
    }
    const observer = new ResizeObserver(sync)
    if (visible) {
      observer.observe(node)
      window.addEventListener('resize', sync)
    } else sync()
    return () => {
      disposed = true
      window.removeEventListener('resize', sync)
      observer.disconnect()
    }
  }, [visible, collapsed])

  function navigate(op: Parameters<typeof navigateBrowser>[0]) {
    setError('')
    void navigateBrowser(op).catch((e) => setError(String(e)))
  }

  useLayoutEffect(() => {
    if (visible && ready && reportUrl) {
      void navigateBrowser({ action: 'open', url: reportUrl })
        .then(() => setError(''))
        .catch(e => setError(String(e)))
        .finally(() => clearReportUrl(''))
    }
  }, [visible, ready, reportUrl, clearReportUrl])

  return <section className="browser-pane" aria-label="浏览器" hidden={!visible} style={{ width }}>
    <form className="browser-bar" onSubmit={(event) => {
      event.preventDefault()
      const url = address.trim()
      if (ready && url) navigate({ action: 'open', url: /^[a-z][\w+.-]*:\/\//i.test(url) ? url : `https://${url}` })
    }}>
      <button type="button" className="icon-button" aria-label="后退" title="后退" disabled={!ready} onClick={() => navigate({ action: 'back' })}><ArrowLeft size={16} /></button>
      <button type="button" className="icon-button" aria-label="前进" title="前进" disabled={!ready} onClick={() => navigate({ action: 'forward' })}><ArrowRight size={16} /></button>
      <button type="button" className="icon-button" aria-label="刷新网页" title="刷新" disabled={!ready} onClick={() => navigate({ action: 'reload' })}><RefreshCw size={15} /></button>
      <input aria-label="网址" placeholder="输入网址，按回车打开" spellCheck={false} value={address} onChange={(e) => setAddress(e.target.value)} onFocus={(e) => e.target.select()} />
      <button type="submit" className="icon-button" aria-label="前往" title="前往" disabled={!ready || !address.trim()}><ArrowRightCircle size={15} /></button>
      <button type="button" className="icon-button" aria-label="选取区域" title={region ? '取消选区' : '选取网页元素作为对话上下文'} aria-pressed={!!region}
        disabled={!ready || busy} onClick={() => changeRegion(region ? 'clear' : 'start')}><MousePointerSquareDashed size={16} /></button>
      <button type="button" className="icon-button" aria-label="收起浏览器" title="收起浏览器，保留网页" onClick={close}><X size={16} /></button>
    </form>
    {region && <div className="browser-region">
      {region.state === 'selected' ? <>
        <span>已选 · {region.tag}</span>
        <button disabled={busy || !region.parent} onClick={() => changeRegion('parent')}><ArrowUp size={13} />扩大到父级</button>
      </> : <span>点击选取网页元素 · Esc 取消</span>}
      <button aria-label="取消选区" title="取消选区" disabled={busy} onClick={() => changeRegion('clear')}><X size={14} /></button>
    </div>}
    {error && <div className="browser-error" role="alert">{error}<button className="text-button" onClick={() => setError('')}>关闭</button></div>}
    <div ref={surface} className="browser-surface" />
    <div role="separator" aria-orientation="vertical" aria-label="调整浏览器宽度" className="browser-divider"
      onPointerDown={(e) => e.currentTarget.setPointerCapture(e.pointerId)}
      onPointerMove={(e) => {
        if (!e.currentTarget.hasPointerCapture(e.pointerId)) return
        const left = e.currentTarget.parentElement!.getBoundingClientRect().left
        setWidth(Math.max(230, Math.min(window.innerWidth - left - 380, e.clientX - left)))
      }} />
  </section>
}
