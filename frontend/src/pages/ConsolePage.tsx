import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { Copy, Pause, Play, Search, TerminalSquare } from 'lucide-react'
import { desktopAvailable, imageLog, runtimeLog } from '../backend'
import type { Engine } from '../settings'

export function ConsolePage({ hidden, connected, engine, drawing }: { hidden: boolean; connected: boolean; engine: Engine; drawing: boolean }) {
  const [image, setImage] = useState(drawing)
  const status = image ? drawing ? '绘图中' : '空闲' : connected ? '已连接' : '未连接'
  const [filter, setFilter] = useState('')
  const [log, setLog] = useState('')
  const [paused, setPaused] = useState(false)
  const [error, setError] = useState('')
  const terminal = useRef<HTMLDivElement>(null)
  const following = useRef(true)
  const filtered = log.split('\n').filter((line) => line.toLowerCase().includes(filter.toLowerCase())).join('\n')
  useLayoutEffect(() => {
    if (!hidden && image && following.current && terminal.current) terminal.current.scrollTop = terminal.current.scrollHeight
  }, [filtered, image, hidden])
  useEffect(() => {
    if (hidden || paused || !desktopAvailable) return
    let active = true
    const refresh = () => void (image ? imageLog() : runtimeLog(engine)).then((text) => {
      if (active) { setLog(text.replace(/\r\n?/g, '\n')); setError('') }
    }).catch((failure: unknown) => { if (active) { setLog(''); setError(String(failure)) } })
    refresh()
    const timer = window.setInterval(refresh, 500)
    return () => { active = false; window.clearInterval(timer) }
  }, [hidden, paused, engine, image])
  const copy = async () => {
    try { await navigator.clipboard.writeText(filtered); setError('') }
    catch (failure) { setError(`复制失败：${String(failure)}`) }
  }
  return (
    <main className="main-panel" hidden={hidden}>
      <header className="section-topbar">
        <div className="topbar-content content-frame">
          <div className="page-title"><TerminalSquare size={16} /><div className="page-title-text"><h1>运行控制台</h1><p>查看本地模型服务的运行输出。</p></div></div>
          <div className="segmented">
            {[false, true].map((value) => <button key={String(value)} className={value === image ? 'selected' : ''} aria-pressed={image === value} onClick={() => {
              if (value === image) return
              following.current = true
              setImage(value); setLog(''); setPaused(false); setFilter('')
            }}>{value ? drawing ? '绘图 · 生成中' : '绘图' : '对话'}</button>)}
          </div>
        </div>
      </header>
      <div className="console-viewport page-scroll">
        <div className="console-page content-frame">
          <div className="console-toolbar">
            <div className="filter-field"><Search size={16} /><input value={filter} onChange={(event) => setFilter(event.target.value)} aria-label="筛选日志" placeholder="筛选日志内容" /></div>
            <button className="secondary-button" disabled={!desktopAvailable} onClick={() => setPaused(!paused)}>{paused ? <Play size={15} /> : <Pause size={15} />}{paused ? '继续刷新' : '暂停刷新'}</button>
            <button className="secondary-button" disabled={!filtered} onClick={() => void copy()}><Copy size={15} />复制结果</button>
          </div>
          {error && <div className="connection-error" role="alert">{error}</div>}
          <div className="terminal" ref={terminal} role="log" aria-label={image ? '绘图运行日志' : '模型运行日志'} onScroll={(event) => {
            const view = event.currentTarget
            following.current = view.scrollHeight - view.clientHeight - view.scrollTop < 36
          }}>
            <div className="terminal-bar"><div><span /><span /><span /></div><span>{image ? 'Qwen Image 2.1' : engine}</span><span>{status}</span></div>
            {filtered ? <pre className="terminal-output">{filtered}</pre> : <div className="terminal-empty"><TerminalSquare size={23} /><strong>暂无运行日志</strong><span>仅显示由本应用启动的模型输出。</span></div>}
          </div>
          <div className="console-foot"><span>最近 64 KiB</span><span>日志可能包含本机路径，请注意保护隐私</span></div>
        </div>
      </div>
    </main>
  )
}
