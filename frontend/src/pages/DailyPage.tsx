import { useEffect, useState } from 'react'
import { ArrowDown, ArrowUp, CalendarDays, ChartLine, CloudSun, History, LoaderCircle, Newspaper, PanelRightClose, PanelRightOpen, Plus, Square, Trash2, X } from 'lucide-react'
import Markdown from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { deleteDaily, generateDaily, loadDaily, saveDaily, stopChat, type DailyReport, type DailySection } from '../backend'
import { PageTabs } from './PageTabs'
import './DailyPage.css'

type Tab = 'reports' | 'config'
const tabs: { id: Tab; label: string }[] = [{ id: 'reports', label: '报告' }, { id: 'config', label: '配置' }]
const templates: Record<DailySection['kind'], { label: string; icon: typeof CloudSun; create: () => DailySection }> = {
  weather: { label: '天气', icon: CloudSun, create: () => ({ kind: 'weather', location: '' }) },
  stock: { label: '股票', icon: ChartLine, create: () => ({ kind: 'stock', stocks: [{ market: 'A股', code: '' }] }) },
  news: { label: '新闻摘要', icon: Newspaper, create: () => ({ kind: 'news', urls: [''], topic: '', priority: '', count: 5 }) },
}

function fields(section: DailySection, change: (next: DailySection) => void) {
  if (section.kind === 'weather') return <label className="field-label">位置
    <input required placeholder="例如：北京通州" value={section.location} onChange={e => change({ ...section, location: e.target.value })} />
  </label>
  if (section.kind === 'stock') return <>
    {section.stocks.map((stock, i) => {
      const update = (key: 'market' | 'code', value: string) => change({ ...section, stocks: section.stocks.map((s, n) => n === i ? { ...s, [key]: value } : s) })
      return <div key={i} className="daily-row">
        <label className="field-label">市场<select value={stock.market} onChange={e => update('market', e.target.value)}>
          {['A股', '港股', '美股'].map(name => <option key={name}>{name}</option>)}
        </select></label>
        <label className="field-label">股票代码<input required placeholder={({ A股: '600519', 港股: '00700', 美股: 'AAPL' })[stock.market]} value={stock.code} onChange={e => update('code', e.target.value.toUpperCase())} /></label>
        <button type="button" className="icon-button" aria-label="移除股票" disabled={section.stocks.length === 1} onClick={() => change({ ...section, stocks: section.stocks.filter((_, n) => n !== i) })}><X size={15} /></button>
      </div>
    })}
    <button type="button" className="text-button" onClick={() => change({ ...section, stocks: [...section.stocks, { market: 'A股', code: '' }] })}><Plus size={14} />添加股票</button>
  </>
  return <>
    {section.urls.map((url, i) => <div key={i} className="daily-row">
      <label className="field-label">新闻列表或 RSS 网址 {i + 1}
        <input required type="url" placeholder="https://" value={url} onChange={e => change({ ...section, urls: section.urls.map((u, n) => n === i ? e.target.value : u) })} />
      </label>
      <button type="button" className="icon-button" aria-label="移除新闻源" disabled={section.urls.length === 1} onClick={() => change({ ...section, urls: section.urls.filter((_, n) => n !== i) })}><X size={15} /></button>
    </div>)}
    <button type="button" className="text-button" onClick={() => change({ ...section, urls: [...section.urls, ''] })}><Plus size={14} />添加来源</button>
    <div className="daily-row">
      <label className="field-label">关注主题<input placeholder="留空则不筛选" value={section.topic} onChange={e => change({ ...section, topic: e.target.value })} /></label>
      <label className="field-label">标题总数<input required type="number" min={1} value={section.count || ''} onChange={e => change({ ...section, count: Number(e.target.value) })} /></label>
    </div>
    <label className="field-label">优先关键词（可选，空格分隔）<input value={section.priority} onChange={e => change({ ...section, priority: e.target.value })} /></label>
  </>
}

function date(time: number) {
  return new Date(time).toLocaleString('zh-CN', { year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', second: '2-digit', hour12: false })
}

function inline(text: string) {
  return text.replace(/\s+/g, ' ').trim().replace(/[\\`*_[\]<>~|&]/g, '\\$&')
}

type ReportEntry = DailyReport['chapters'][number]['entries'][number]

function priceTrend(company: string, prices: NonNullable<ReportEntry['prices']>, interpretation?: string) {
  const percent = (from: number, to: number) => `${to > from ? '+' : ''}${((to / from - 1) * 100).toFixed(2)}%`
  const changes = prices.slice(1)
  const up = changes.filter((p, i) => p.close > prices[i].close).length
  const down = changes.filter((p, i) => p.close < prices[i].close).length
  const first = prices[0]
  const last = prices[prices.length - 1]
  const moves = prices.filter((p, i) => !i || p.close !== prices[i - 1].close)
  const path = [`${first.date.slice(5)} 起点 ${first.close}`]
  for (let i = 1; i < moves.length - 1; i++) {
    const point = moves[i]
    const rising = point.close > moves[i - 1].close
    if (rising !== (moves[i + 1].close > point.close)) {
      path.push(`${point.date.slice(5)} ${rising ? '高点' : '低点'} ${point.close}`)
    }
  }
  path.push(`${last.date.slice(5)} 最新 ${last.close}`)
  const lines = [
    `#### ${company} · 近 ${changes.length} 个交易日 ${percent(first.close, last.close)}`,
    ...(interpretation ? [`**AI 解读**　${inline(interpretation)}`] : []),
    path.join(' → '),
    `*${up} 涨 · ${down} 跌 · ${changes.length - up - down} 平*`,
  ]
  return lines.join('\n\n')
}

function stockMarkdown(entries: ReportEntry[], link: (entry: ReportEntry) => string) {
  const rows = ['| 股票 | 价格 | 涨跌（涨幅） | 行情时间 |', '| --- | --- | --- | --- |']
  const trends: string[] = []
  const news: string[] = []
  let company = ''
  for (const entry of entries) {
    if (!entry.url) {
      company = inline(entry.title.split(' · ')[0])
      if (entry.prices && entry.prices.length >= 2) trends.push(priceTrend(company, entry.prices, entry.interpretation))
      const [quote, time = ''] = entry.detail.split(' · ')
      const [price, change = ''] = quote.split('涨跌 ')
      rows.push(`| ${inline(entry.title)} | ${inline(price)} | ${inline(change)} | ${inline(time)} |`)
    } else {
      if (company) {
        news.push(`#### ${company}`)
        company = ''
      }
      news.push(`- ${link(entry)}　${inline(entry.detail.split(' ')[0])}`)
    }
  }
  const blocks = [rows.join('\n')]
  if (trends.length) blocks.push('### 近期走势', ...trends, '*按相邻交易日价格计算，未收盘时最后一日为盘中数据。*')
  if (news.length) blocks.push('### 个股资讯', news.join('\n'))
  return blocks
}

function ReportDocument({ report, onOpen }: { report: DailyReport; onOpen: (url: string) => void }) {
  const day = new Date(report.time)
  const links = new Map<string, string>()
  function link(entry: ReportEntry) {
    const ref = `#article-${links.size}`
    links.set(ref, entry.url)
    return `[${inline(entry.title)}](${ref})`
  }
  const blocks = [
    `# ${day.toLocaleDateString('zh-CN', { dateStyle: 'long' })} 日报`,
    `*${day.toLocaleDateString('zh-CN', { weekday: 'long' })} · ${day.toLocaleTimeString('zh-CN', { hour12: false })} 创建*`,
  ]
  for (const [i, chapter] of report.chapters.entries()) {
    const topic = chapter.title.startsWith('新闻摘要 · ') ? chapter.title.slice('新闻摘要 · '.length) : ''
    blocks.push(`## ${i + 1}. ${topic ? '新闻摘要' : inline(chapter.title)}`)
    if (topic) blocks.push(`*关注主题：${inline(topic)}*`)
    const headlines = chapter.entries.length > 0 && chapter.entries.every(entry => entry.url && !entry.detail)
    if (headlines) blocks.push('**标题速览**')
    if (chapter.text) blocks.push(chapter.text)
    if (chapter.entries.some(entry => !entry.url)) {
      blocks.push(...stockMarkdown(chapter.entries, link))
    } else if (headlines) {
      blocks.push(chapter.entries.map(entry => `- ${link(entry)}`).join('\n'))
    } else {
      for (const [index, entry] of chapter.entries.entries()) {
        blocks.push(`### ${index + 1}. ${link(entry)}`, entry.detail)
      }
    }
    if (chapter.warnings.length) blocks.push(chapter.warnings.map(w => `> ${inline(w)}`).join('  \n'))
    if (chapter.source) blocks.push(`*来源：${inline(chapter.source)}*`)
  }
  return <Markdown remarkPlugins={[remarkGfm]} components={{
    a: ({ href, children }) => {
      const url = href && links.get(href)
      return url ? <a href={url} onClick={e => { e.preventDefault(); onOpen(url) }}>{children}</a> : <>{children}</>
    },
    img: ({ alt }) => <>{alt}</>,
    table: ({ children }) => <div className="markdown-table"><table>{children}</table></div>,
  }}>{blocks.join('\n\n')}</Markdown>
}

type Props = { hidden: boolean; connected: boolean; blocked: boolean; onBusy: (busy: boolean) => void; onOpen: (url: string) => void }

export function DailyPage({ hidden, connected, blocked, onBusy, onOpen }: Props) {
  const [tab, setTab] = useState<Tab>('reports')
  const [sections, setSections] = useState<DailySection[]>([])
  const [history, setHistory] = useState<DailyReport[]>([])
  const [active, setActive] = useState('')
  const [checked, setChecked] = useState<string[]>([])
  const [managing, setManaging] = useState(false)
  const [historyCollapsed, setHistoryCollapsed] = useState(false)
  const [loaded, setLoaded] = useState(false)
  const [dirty, setDirty] = useState(false)
  const [saving, setSaving] = useState(false)
  const [request, setRequest] = useState('')
  const [running, setRunning] = useState('')
  const [progress, setProgress] = useState('')
  const [error, setError] = useState('')
  const report = history.find(r => r.id === active) ?? history[0]
  const busy = saving || !!request

  useEffect(() => {
    if (hidden || loaded) return
    let ignore = false
    void loadDaily().then(data => {
      if (ignore) return
      setHistory(data.history)
      setSections(data.sections)
      setLoaded(true)
      setError('')
    }).catch(e => { if (!ignore) setError(String(e)) })
    return () => { ignore = true }
  }, [hidden, loaded])

  function edit(next: DailySection[]) {
    setDirty(true)
    setSections(next)
    setError('')
  }

  function move(index: number, offset: number) {
    const next = [...sections]
    const [item] = next.splice(index, 1)
    next.splice(index + offset, 0, item)
    edit(next)
  }

  async function save() {
    setSaving(true)
    setError('')
    try {
      const next = sections.map((s): DailySection => {
        if (s.kind === 'weather') return { ...s, location: s.location.trim() }
        if (s.kind === 'stock') return { ...s, stocks: s.stocks.map(stock => ({ ...stock, code: stock.code.trim() })) }
        return { ...s, topic: s.topic.trim(), priority: s.priority.trim(), urls: s.urls.map(url => url.trim()) }
      })
      await saveDaily(next)
      setSections(next)
      setDirty(false)
      setTab('reports')
    } catch (e) { setError(String(e)) }
    finally { setSaving(false) }
  }

  async function generate(resume: string | null = null) {
    const id = crypto.randomUUID()
    setTab('reports')
    setError('')
    setRequest(id)
    setRunning(resume ?? id)
    setActive(resume ?? id)
    setManaging(false)
    setChecked([])
    onBusy(true)
    setProgress('正在准备日报…')
    let listening = true
    function update(next: DailyReport) {
      if (!listening) return
      setHistory(prev => {
        const index = prev.findIndex(r => r.id === next.id)
        return index < 0 ? [next, ...prev] : prev.map((r, i) => i === index ? next : r)
      })
    }
    try {
      update(await generateDaily(id, resume, text => { if (listening) setProgress(text) }, update))
    } catch (e) { setError(String(e)) }
    finally { listening = false; setRequest(''); setRunning(''); onBusy(false) }
  }

  async function remove(ids: string[]) {
    if (!window.confirm(`确定删除选中的 ${ids.length} 份日报？删除后无法恢复。`)) return
    setSaving(true)
    setError('')
    try {
      await deleteDaily(ids)
      setHistory(prev => prev.filter(r => !ids.includes(r.id)))
      setChecked([])
      setManaging(false)
    } catch (e) { setError(String(e)) }
    finally { setSaving(false) }
  }

  async function stop() {
    if (!request) return
    try {
      if (!await stopChat(request)) setError('未能停止，请检查日报是否已完成。')
    } catch (e) { setError(String(e)) }
  }

  return <main className="main-panel daily" hidden={hidden}>
    <header className="section-topbar"><div className="topbar-content content-frame">
      <div className="page-title"><CalendarDays size={16} /><div className="page-title-text"><h1>日报</h1><p>按你的关注内容生成</p></div></div>
      {request ? <button className="secondary-button" onClick={() => void stop()}><Square size={13} />停止生成</button>
        : <button className="primary-button" disabled={blocked || !loaded || busy || dirty || !sections.length} onClick={() => void generate()}>生成日报</button>}
    </div></header>
    <div className="page-scroll"><div className="page-content content-frame">
      <div className="daily-tabs">
        <PageTabs id="daily" label="日报" tabs={tabs} selected={tab} onSelect={setTab} />
        {tab === 'reports' && report && <button className="icon-button" aria-controls="daily-history" aria-expanded={!historyCollapsed}
          aria-label={historyCollapsed ? '展开历史目录' : '折叠历史目录'} title={historyCollapsed ? '展开历史目录' : '折叠历史目录'}
          onClick={() => setHistoryCollapsed(value => !value)}>
          {historyCollapsed ? <PanelRightOpen size={17} /> : <PanelRightClose size={17} />}
        </button>}
      </div>
      <div role="tabpanel" id="daily-panel" aria-labelledby={`daily-tab-${tab}`}>
        {error && <p className="storage-error" role="alert">{error}</p>}
        {request && <p className="daily-progress" role="status"><LoaderCircle size={15} className="loading-icon" />{progress}</p>}
        {loaded && !connected && sections.some(s => s.kind === 'news') && <p className="daily-hint">新闻摘要需要连接本地模型；未连接时只生成其他章节。</p>}
        {loaded && tab === 'config' && <form onSubmit={e => { e.preventDefault(); void save() }}>
          <fieldset disabled={busy}>
            <div className="section-heading"><div><h2>章节顺序</h2><p>可重复添加，同一章可配置多只股票或多个新闻源。</p></div>
              <button className="primary-button" disabled={!dirty} type="submit">保存配置</button>
            </div>
            {sections.map((s, i) => {
              const { label, icon: Icon } = templates[s.kind]
              return <section className="surface-card" key={i}>
                <div className="card-heading"><h2><Icon size={16} />第 {i + 1} 章 · {label}</h2>
                  <div className="action-group">
                    <button type="button" className="icon-button" aria-label={`上移第${i + 1}章`} disabled={!i} onClick={() => move(i, -1)}><ArrowUp size={15} /></button>
                    <button type="button" className="icon-button" aria-label={`下移第${i + 1}章`} disabled={i === sections.length - 1} onClick={() => move(i, 1)}><ArrowDown size={15} /></button>
                    <button type="button" className="icon-button" aria-label={`移除第${i + 1}章`} onClick={() => edit(sections.filter((_, n) => n !== i))}><Trash2 size={15} /></button>
                  </div>
                </div>
                {fields(s, next => edit(sections.map((item, n) => n === i ? next : item)))}
              </section>
            })}
            <div className="action-group daily-add">{Object.values(templates).map(({ label, create }) =>
              <button key={label} type="button" className="secondary-button" onClick={() => edit([...sections, create()])}><Plus size={14} />{label}</button>)}</div>
          </fieldset>
        </form>}
        {loaded && tab === 'reports' && <>
          {(dirty || !sections.length) && <button className="text-button" onClick={() => setTab('config')}>{dirty ? '请先保存配置' : '添加日报章节'} →</button>}
          {!report ? <div className="daily-empty"><h2>{sections.length ? '本期内容' : '暂无日报'}</h2>
            {sections.map((s, i) => {
              const { icon: Icon, label } = templates[s.kind]
              return <div className="daily-outline" key={i}><Icon size={18} /><strong>{label}</strong>
                <span>{s.kind === 'weather' ? s.location : s.kind === 'stock' ? s.stocks.map(stock => stock.code).join('、') : `${s.urls.length} 个来源 · ${s.count} 条标题`}</span>
              </div>
            })}
          </div> : <div className={historyCollapsed ? 'daily-layout collapsed' : 'daily-layout'}>
            <article className="daily-report">
              {!!report.pending.length && running !== report.id && <div className="daily-resume">
                <span>未完成 · 将按原配置从第 {report.chapters.length + 1} 章继续</span>
                <button className="secondary-button" disabled={busy || blocked} onClick={() => void generate(report.id)}>继续生成</button>
              </div>}
              <ReportDocument report={report} onOpen={onOpen} />
            </article>
            <aside id="daily-history" className="daily-history" aria-label="历史日报" hidden={historyCollapsed}>
              <div className="daily-picker">
                <strong><History size={15} />历史 <span>{history.length}</span></strong>
                <button className="text-button" disabled={busy} onClick={() => { setManaging(!managing); setChecked([]) }}>{managing ? '完成' : '管理'}</button>
              </div>
              {managing && <div className="daily-picker"><label><input type="checkbox" checked={checked.length === history.length} onChange={e => setChecked(e.target.checked ? history.map(r => r.id) : [])} />全选</label>
                <button className="text-button" disabled={busy || !checked.length} onClick={() => void remove(checked)}>删除{checked.length ? ` (${checked.length})` : ''}</button>
              </div>}
              <div className="daily-list">
                {history.map(r => <div className={`daily-item ${report.id === r.id ? 'selected' : ''}`} key={r.id}>
                  {managing && <input type="checkbox" aria-label={`选择 ${date(r.time)}`} checked={checked.includes(r.id)} onChange={e => setChecked(e.target.checked ? [...checked, r.id] : checked.filter(id => id !== r.id))} />}
                  <button className="daily-date" aria-current={report.id === r.id ? 'true' : undefined} title={date(r.time)} onClick={e => {
                    setActive(r.id)
                    e.currentTarget.closest('.page-scroll')?.scrollTo({ top: 0 })
                  }}>
                    {new Date(r.time).toLocaleDateString('zh-CN')}
                    <small>{new Date(r.time).toLocaleTimeString('zh-CN', { hour12: false })} · {r.pending.length ? (running === r.id ? '生成中' : '未完成') : `${r.chapters.length} 章`}</small>
                    {!!r.pending.length && <progress aria-label="章节进度" value={r.chapters.length} max={r.chapters.length + r.pending.length} />}
                  </button>
                  {!managing && <button className="icon-button history-delete" aria-label={`删除 ${date(r.time)}`} disabled={busy} onClick={() => void remove([r.id])}><Trash2 size={13} /></button>}
                </div>)}
              </div>
            </aside>
          </div>}
        </>}
      </div>
    </div></div>
  </main>
}
