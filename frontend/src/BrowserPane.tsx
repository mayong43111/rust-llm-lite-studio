import { useCallback, useLayoutEffect, useRef, useState } from 'react'
import { ArrowLeft, ArrowRight, ArrowRightCircle, ArrowUp, MousePointerSquareDashed, Plus, RefreshCw, X } from 'lucide-react'
import { changeBrowserTab, layoutBrowser, navigateBrowser, type BrowserEvent, type BrowserTab, type RegionStatus } from './backend'

type BrowserProps = {
  visible: boolean
  collapsed: boolean
  close: () => void
  region: RegionStatus | null
  changeRegion: (action: 'start' | 'parent' | 'clear') => void
  regionStarting: boolean
  onTabChanged: () => void
  busy: boolean
  reportUrl: string
  clearReportUrl: (value: string) => void
}

export function BrowserPane({ visible, collapsed, close, region, changeRegion, regionStarting, onTabChanged, busy, reportUrl, clearReportUrl }: BrowserProps) {
  const surface = useRef<HTMLDivElement>(null)
  const addressInput = useRef<HTMLInputElement>(null)
  const [width, setWidth] = useState<number>()
  const [address, setAddress] = useState('')
  const [error, setError] = useState('')
  const [ready, setReady] = useState(false)
  const queue = useRef(Promise.resolve())
  const initialized = useRef(false)
  const tabState = useRef<{ tabs: BrowserTab[]; active: number | null }>({ tabs: [], active: null })
  const [tabs, setTabs] = useState<BrowserTab[]>([])
  const [active, setActive] = useState<number | null>(null)

  const onBrowserEvent = useCallback((event: BrowserEvent) => {
    if (event.type === 'error') { setError(event.message); return }
    const previous = tabState.current
    const next = event.type === 'state'
      ? { tabs: event.tabs, active: event.active }
      : { ...previous, tabs: previous.tabs.map(tab => tab.id === event.tab.id ? event.tab : tab) }
    const oldTab = previous.tabs.find(tab => tab.id === previous.active)
    const newTab = next.tabs.find(tab => tab.id === next.active)
    tabState.current = next
    setTabs(next.tabs)
    setActive(next.active)
    if (previous.active !== next.active || oldTab?.url !== newTab?.url) {
      setAddress(!newTab || newTab.url === 'about:blank' ? '' : newTab.url)
    }
    if (previous.active !== null && previous.active !== next.active) onTabChanged()
  }, [onTabChanged])

  useLayoutEffect(() => {
    const node = surface.current
    if (!node || (!visible && !initialized.current)) return
    initialized.current = true
    let disposed = false
    const sync = () => {
      queue.current = queue.current.then(async () => {
        if (disposed) return
        const rect = visible ? node.getBoundingClientRect() : null
        await layoutBrowser(rect, busy || regionStarting, onBrowserEvent)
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
  }, [visible, collapsed, busy, regionStarting, onBrowserEvent])

  function tabAction(action: Parameters<typeof changeBrowserTab>[0]) {
    setError('')
    void changeBrowserTab(action).then(() => {
      if (action.action === 'new') addressInput.current?.focus()
    }).catch((e) => setError(String(e)))
  }

  function navigate(op: Parameters<typeof navigateBrowser>[0]) {
    setError('')
    void navigateBrowser(op).catch((e) => setError(String(e)))
  }

  function openAddress(shortcut = false) {
    let url = address.trim()
    if (!ready || !url) return
    if (shortcut && /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/i.test(url)) url = `www.${url}.com`
    navigate({ action: 'open', url: /^[a-z][\w+.-]*:\/\//i.test(url) ? url : `https://${url}` })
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
    <div className="browser-tabs">
      <div className="browser-tab-list" role="tablist" aria-label="浏览器标签页">
        {tabs.map((tab) => <div key={tab.id} className={`browser-tab ${tab.id === active ? 'active' : ''}`}>
          <button type="button" role="tab" aria-selected={tab.id === active} disabled={!ready || busy || regionStarting}
            title={tab.title || tab.url} onClick={() => tabAction({ action: 'select', id: tab.id })}
            onKeyDown={(event) => {
              const index = tabs.findIndex(item => item.id === tab.id)
              const next = event.key === 'ArrowRight' ? (index + 1) % tabs.length : event.key === 'ArrowLeft' ? (index + tabs.length - 1) % tabs.length : -1
              if (next >= 0) { event.preventDefault(); tabAction({ action: 'select', id: tabs[next].id }) }
            }}>{tab.title || (tab.url === 'about:blank' ? '新标签页' : tab.url)}</button>
          <button type="button" className="browser-tab-close" aria-label={`关闭标签页 ${tab.title || '新标签页'}`}
            disabled={!ready || busy || regionStarting} onClick={() => tabAction({ action: 'close', id: tab.id })}><X size={13} /></button>
        </div>)}
      </div>
      <button type="button" className="icon-button browser-tab-new" aria-label="新建标签页" title="新建标签页"
        disabled={!ready || busy || regionStarting} onClick={() => tabAction({ action: 'new' })}><Plus size={16} /></button>
    </div>
    <form className="browser-bar" onSubmit={(event) => {
      event.preventDefault()
      openAddress()
    }}>
      <button type="button" className="icon-button" aria-label="后退" title="后退" disabled={!ready} onClick={() => navigate({ action: 'back' })}><ArrowLeft size={16} /></button>
      <button type="button" className="icon-button" aria-label="前进" title="前进" disabled={!ready} onClick={() => navigate({ action: 'forward' })}><ArrowRight size={16} /></button>
      <button type="button" className="icon-button" aria-label="刷新网页" title="刷新" disabled={!ready} onClick={() => navigate({ action: 'reload' })}><RefreshCw size={15} /></button>
      <input ref={addressInput} aria-label="网址" placeholder="输入网址，按回车打开" title="输入网站名称后按 Ctrl+Enter 补全 www. 和 .com"
        spellCheck={false} value={address} onChange={(e) => setAddress(e.target.value)} onFocus={(e) => e.target.select()}
        onKeyDown={(e) => {
          if (e.key === 'Enter' && e.ctrlKey && !e.altKey && !e.shiftKey && !e.metaKey && !e.nativeEvent.isComposing) {
            e.preventDefault()
            if (!e.repeat) openAddress(true)
          }
        }} />
      <button type="submit" className="icon-button" aria-label="前往" title="前往" disabled={!ready || !address.trim()}><ArrowRightCircle size={15} /></button>
      <button type="button" className="icon-button" aria-label="选取区域" title={region ? '取消选区' : '选取网页元素作为对话上下文'} aria-pressed={!!region}
        disabled={!ready || busy || regionStarting} onClick={() => changeRegion(region ? 'clear' : 'start')}><MousePointerSquareDashed size={16} /></button>
      <button type="button" className="icon-button" aria-label="收起浏览器" title="收起浏览器，保留网页" onClick={close}><X size={16} /></button>
    </form>
    {regionStarting && <div className="browser-region" role="status"><span>等待网页加载后开始选取…</span></div>}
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
