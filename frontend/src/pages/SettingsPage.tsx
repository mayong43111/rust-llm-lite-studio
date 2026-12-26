import { useEffect, useState } from 'react'
import { RotateCcw, Settings2 } from 'lucide-react'
import { PageTabs } from './PageTabs'
import { browserProxy, clearBrowserCookies, desktopAvailable, downloadTasks, saveBrowserProxy, testModelRoutes } from '../backend'
import type { BrowserProxy, Connection } from '../backend'
import { defaultSettings, engines, modelEngine, networkOptions, switchEngine, validateSettings } from '../settings'
import type { AppSettings, Engine } from '../settings'
import { displayPath } from '../paths'

export type SettingsSection = 'runtime' | 'inference' | 'network' | 'appearance'
const defaultBrowserProxy: BrowserProxy = { mode: 'off', address: '', domains: '' }
const proxyModes = { off: '关闭代理', all: '全部代理', auto: '自动切换' } as const
const sections: { id: SettingsSection; label: string }[] = [
  { id: 'runtime', label: '运行信息' },
  { id: 'inference', label: '推理与引擎' },
  { id: 'network', label: '网络与镜像' },
  { id: 'appearance', label: '外观' },
]

function NumberField({ label, value, min, max, step, onChange }: { label: string; value: string; min: number; max: number; step: number; onChange: (value: string) => void }) {
  const number = Number(value)
  const slider = value !== '' && Number.isFinite(number) ? Math.min(max, Math.max(min, number)) : min
  return <div className="parameter-row"><label htmlFor={`setting-${label}`}>{label}</label><input aria-label={`${label}滑块`} type="range" min={min} max={max} step={step} value={slider} onChange={(event) => onChange(event.target.value)} /><input id={`setting-${label}`} className="number-field" type="number" min={min} max={max} step={step} value={value} onChange={(event) => onChange(event.target.value)} /></div>
}

export function SettingsPage({ hidden, section, onSection, theme, onTheme, connection, settings, activeSettings, onSave, onRestart, busy }: { hidden: boolean; section: SettingsSection; onSection: (section: SettingsSection) => void; theme: 'light' | 'dark'; onTheme: (theme: 'light' | 'dark') => void; connection: Connection | null; settings: AppSettings; activeSettings: AppSettings | null; onSave: (settings: AppSettings) => boolean; onRestart: () => void; busy: boolean }) {
  const [fields, setFields] = useState<AppSettings>(settings)
  const strata = fields.engine === 'Strata'
  const canRestart = settings.modelPath && modelEngine(settings.modelPath) === settings.engine &&
    (settings.engine === 'Strata' || settings.enginePath) && fields.engine === settings.engine && fields.context === settings.context
  async function checkSwitch() {
    if (busy || connection) throw new Error('请先在「模型管理」断开或停止模型，并结束当前任务。')
    if (!desktopAvailable) return
    const [tasks, failure] = await downloadTasks(settings.engine)
    if (failure) throw new Error(failure)
    if (tasks.some((task) => ['running', 'queued', 'pausing', 'cancelling'].includes(task.state))) {
      throw new Error('请先在「下载任务」中暂停全部下载，等待暂停完成后再切换引擎。')
    }
  }
  async function selectEngine(engine: Engine) {
    if (engine === fields.engine) return
    setSaving(true)
    try {
      if (engine !== settings.engine) await checkSwitch()
      setFields(engine === settings.engine ? settings : switchEngine(fields, engine))
      setRouteResult('')
      setNotice('保存设置后，模型库、搜索和下载将切换至所选引擎。')
    } catch (error) { setNotice(error instanceof Error ? error.message : String(error)) }
    finally { setSaving(false) }
  }
  const [loadedSettings, setLoadedSettings] = useState(settings)
  const [notice, setNotice] = useState('')
  const [routeResult, setRouteResult] = useState('')
  const [testingRoutes, setTestingRoutes] = useState(false)
  const [savedProxy, setSavedProxy] = useState<BrowserProxy>(defaultBrowserProxy)
  const [proxy, setProxy] = useState<BrowserProxy>(defaultBrowserProxy)
  const [proxyError, setProxyError] = useState('')
  const [saving, setSaving] = useState(false)
  const [clearingCookies, setClearingCookies] = useState(false)
  const [cookieNotice, setCookieNotice] = useState('')
  useEffect(() => {
    if (!desktopAvailable) return
    void browserProxy().then((config) => {
      setSavedProxy(config)
      setProxy(config)
    }).catch((error) => setProxyError(String(error)))
  }, [])
  function editProxy(change: Partial<BrowserProxy>) {
    setProxy((current) => ({ ...current, ...change }))
    setNotice('')
  }
  async function clearCookies() {
    if (!window.confirm('清除内置浏览器所有网站的 Cookie？这会关闭所有浏览器标签页，网站可能需要重新登录。其他网站数据不会清除。')) return
    setClearingCookies(true)
    setCookieNotice('')
    try {
      await clearBrowserCookies()
      setCookieNotice('Cookie 已清除。')
    } catch (error) {
      setCookieNotice(`清除 Cookie 失败：${String(error)}`)
    } finally { setClearingCookies(false) }
  }
  async function save() {
    const error = validateSettings(fields)
    if (error) { setNotice(error); return }
    const changed = proxy.mode !== savedProxy.mode || proxy.address !== savedProxy.address || proxy.domains !== savedProxy.domains
    setSaving(true)
    try {
      if (fields.engine !== settings.engine) await checkSwitch()
      if (desktopAvailable && (changed || proxyError && section === 'network')) {
        if (busy) { setNotice('请先结束当前任务再更改浏览器代理。'); return }
        await saveBrowserProxy(proxy)
        setSavedProxy(proxy)
        setProxyError('')
      }
      setNotice(onSave(fields) ? '设置已保存' : '无法保存常规设置，请检查本地存储。')
    } catch (failure) {
      setNotice(`保存设置失败：${String(failure)}`)
    } finally { setSaving(false) }
  }
  if (settings !== loadedSettings) {
    setLoadedSettings(settings)
    setFields(settings)
  }
  const set = <K extends keyof AppSettings>(key: K, value: AppSettings[K]) => { setNotice(''); setFields((current) => ({ ...current, [key]: value })) }
  const numberField = (label: string, key: 'temperature' | 'topP' | 'maxTokens' | 'context' | 'threads' | 'layers' | 'browserReadChars', min: number, max: number, step: number) =>
    <NumberField label={label} value={fields[key]} min={min} max={max} step={step} onChange={(value) => set(key, value)} />

  return (
    <main className="main-panel" hidden={hidden}>
      <header className="section-topbar">
        <div className="topbar-content content-frame">
          <div className="page-title"><Settings2 size={16} /><div className="page-title-text"><h1>设置</h1><p>管理运行环境、推理参数与网络配置。</p></div></div>
          <span className={`connection-badge ${connection ? 'connected' : ''}`}><span />{connection ? '服务已连接' : '未连接'}</span>
        </div>
      </header>
      <div className="settings-layout">
        <div className="settings-content">
          <div className="settings-tabs-viewport">
            <div className="content-frame settings-tabs-content">
              <PageTabs id="settings" label="设置分类" tabs={sections} selected={section} onSelect={onSection} />
            </div>
          </div>
          <div className="settings-body page-scroll" key={section} id="settings-panel" role="tabpanel" aria-labelledby={`settings-tab-${section}`} tabIndex={0}>
            <div className="content-frame settings-body-content">
                {section === 'runtime' && <>
                  <section className="settings-group"><div className="section-heading"><h2>当前运行</h2><span className="muted-badge">{connection ? '已连接' : '未连接'}</span></div>
                    <div className="surface-card runtime-card"><div className="info-list">{[
                      ['服务地址', connection ? `127.0.0.1:${connection.port}` : '—'],
                      ['模型权重', connection?.model ?? '—'],
                      ['运行引擎', activeSettings?.engine ?? (connection ? '外部服务' : '—')],
                      ['推理后端', activeSettings ? (activeSettings.engine === 'Strata' ? '本机预设' : activeSettings.backend) : '—'],
                      ['视觉组件', activeSettings?.projectorPath || (connection?.vision ? '已启用' : '—')],
                      ['上下文', activeSettings?.context ?? '—'],
                    ].map(([label, value]) => <div key={label}><span>{label}</span><strong title={displayPath(value)}>{displayPath(value)}</strong></div>)}</div></div>
                  </section>
                  <section className="settings-group"><div className="section-heading"><h2>下次启动</h2></div><div className="surface-card runtime-card"><div className="info-list">{[['模型权重', settings.modelPath], ['运行引擎', settings.engine], ['推理后端', settings.engine === 'Strata' ? '本机预设' : settings.backend]].map(([label, value]) => <div key={label}><span>{label}</span><strong title={displayPath(value)}>{displayPath(value) || '—'}</strong></div>)}</div></div></section>
                </>}
                {section === 'inference' && <>
                  <section className="settings-group"><div className="section-heading"><div><h2>推理参数</h2><p>保存后用于下一条消息。</p></div></div><div className="surface-card"><div className="parameter-list">{numberField('温度', 'temperature', 0, 2, 0.01)}{numberField('Top P', 'topP', 0.01, 1, 0.01)}{numberField('回复上限', 'maxTokens', 1, 65536, 1)}</div></div></section>
                  <section className="settings-group"><div className="section-heading"><div><h2>引擎启动参数</h2><p>当前引擎：{settings.engine}。切换前请先停止模型、暂停下载，再选择引擎并保存。</p></div></div>
                    <div className="surface-card">
                      <div className="backend-row"><span>运行引擎</span><div className="segmented">
                        {engines.map((engine) => <button key={engine} disabled={saving || testingRoutes} className={fields.engine === engine ? 'selected' : ''} aria-pressed={fields.engine === engine} onClick={() => void selectEngine(engine)}>{engine}</button>)}
                      </div></div>
                      {strata ? <>
                        <div className="backend-row"><span>上下文预设</span><div className="segmented">{['4096', '8192'].map((size) => <button key={size} className={fields.context === size ? 'selected' : ''} aria-pressed={fields.context === size} onClick={() => set('context', size)}>{size}</button>)}</div></div>
                        <div className="settings-note">{fields.modelPath ? displayPath(fields.modelPath) : '请在「模型管理」选择 Qwen4 Compact、Balanced 或 Ultra。'}<br />需已安装 Strata q4-lite 运行环境和对应的本机预设。应用将自动加载 PLE 组件。</div>
                      </> : <>
                        <div className="backend-row"><span>推理后端</span><div className="segmented">{(['CPU', 'OpenCL', 'Vulkan'] as const).map((item) => <button key={item} className={fields.backend === item ? 'selected' : ''} aria-pressed={fields.backend === item} onClick={() => set('backend', item)}>{item}</button>)}</div></div>
                        <div className="parameter-list">{numberField('上下文', 'context', 512, 1048576, 512)}{numberField('CPU 线程', 'threads', 1, 256, 1)}{fields.backend !== 'CPU' && numberField('GPU 层数', 'layers', 0, 999, 1)}</div>
                      </>}
                    </div>
                  </section>
                </>}
                {section === 'network' && <>
                  <div className="settings-note">本地问答无需联网。浏览网页请切换到左侧「浏览器」模式。</div>
                  {desktopAvailable && <section className="settings-group">
                    <div className="section-heading"><div><h2>浏览器代理</h2><p>仅用于内置浏览器。修改后保存将关闭所有浏览器标签页，重新展开时生效。</p></div></div>
                    <div className="surface-card">
                      {proxyError && <div className="settings-note" role="alert">{proxyError}</div>}
                      <div className="option-grid">{(['off', 'all', 'auto'] as const).map((mode) => <button key={mode} disabled={saving} className={proxy.mode === mode ? 'selected' : ''} aria-pressed={proxy.mode === mode} onClick={() => editProxy({ mode })}>{proxyModes[mode]}</button>)}</div>
                      {proxy.mode !== 'off' && <label className="field-label">HTTP 代理地址<input value={proxy.address} disabled={saving} onChange={(event) => editProxy({ address: event.target.value })} placeholder="http://localhost:8080" /></label>}
                      {proxy.mode === 'auto' && <label className="field-label">代理域名（含子域名，多个用逗号分隔，其余直连）<input value={proxy.domains} disabled={saving} onChange={(event) => editProxy({ domains: event.target.value })} placeholder="google.com, gstatic.com, googleapis.com" /></label>}
                    </div>
                  </section>}
                  {desktopAvailable && <section className="settings-group">
                    <div className="section-heading"><div><h2>浏览器 Cookie</h2><p>默认保留网站 Cookie；清除后可能需要重新登录。</p></div></div>
                    <div className="surface-card">
                      <button className="secondary-button" disabled={busy || saving || clearingCookies} onClick={() => void clearCookies()}>{clearingCookies ? '清除中…' : '清除所有 Cookie'}</button>
                      {cookieNotice && <div className="settings-note" role="status">{cookieNotice}</div>}
                    </div>
                  </section>}
                  <section className="settings-group"><div className="section-heading"><div><h2>网页读取</h2><p>正文按段读取；提高字数可减少分段次数，但会增加单次提供给模型的网页内容。</p></div></div>
                    <div className="surface-card"><div className="parameter-list">{numberField('网页正文分段字数', 'browserReadChars', 800, 10000, 200)}</div></div>
                  </section>
                  <section className="settings-group"><div className="section-heading"><div><h2>网络代理</h2><p>用于模型搜索和下载，留空直连。</p></div></div>
                    <div className="surface-card">
                      <div className="network-proxy-fields"><label className="field-label">模型代理<input value={fields.modelProxy} onChange={(event) => set('modelProxy', event.target.value)} placeholder="留空直连" /></label></div>
                      <div className="field-label">模型代理策略<div className="option-grid">{(['全部直连', '仅元数据', '全部使用代理', '自动尝试'] as const).map((item) => <button key={item} className={fields.proxyMode === item ? 'selected' : ''} aria-pressed={fields.proxyMode === item} onClick={() => set('proxyMode', item)}>{item}</button>)}</div></div>
                    </div>
                  </section>
                  <section className="settings-group"><div className="section-heading"><div><h2>Hugging Face 镜像</h2><p>选择模型仓库的访问线路。</p></div></div>
                    <div className="surface-card">
                      <div className="field-label">访问线路<div className="option-grid">{(['自动选择', '仅官方', '仅镜像', '仅自定义'] as const).map((item) => <button key={item} className={fields.route === item ? 'selected' : ''} aria-pressed={fields.route === item} onClick={() => set('route', item)}>{item}</button>)}</div></div>
                      <label className="field-label">自定义镜像<input value={fields.mirrors} onChange={(event) => set('mirrors', event.target.value)} placeholder="https://…  多个地址用分号分隔" /></label>
                      <button className="secondary-button test-routes" disabled={!desktopAvailable || testingRoutes} onClick={() => {
                        const error = validateSettings(fields)
                        if (error) { setNotice(error); return }
                        setTestingRoutes(true)
                        void testModelRoutes(networkOptions({ ...fields, engine: settings.engine })).then(setRouteResult).catch((failure: unknown) => setRouteResult(String(failure))).finally(() => setTestingRoutes(false))
                      }}>{testingRoutes ? '测试中…' : '测试全部线路'}</button>
                      {routeResult && <pre className="route-results">{routeResult}</pre>}
                    </div>
                  </section>
                </>}
                {section === 'appearance' && <section className="settings-group"><div className="section-heading"><div><h2>外观</h2><p>选择界面主题。</p></div></div><div className="surface-card"><div className="backend-row"><span>界面主题</span><div className="segmented" aria-label="界面外观"><button className={theme === 'light' ? 'selected' : ''} aria-pressed={theme === 'light'} onClick={() => onTheme('light')}>浅色</button><button className={theme === 'dark' ? 'selected' : ''} aria-pressed={theme === 'dark'} onClick={() => onTheme('dark')}>深色</button></div></div></div></section>}
            </div>
          </div>
        </div>
        <div className="settings-footer">
          <div className="settings-footer-content content-frame">
            {notice && <span className="settings-footnote" role="status">{notice}</span>}
            {section === 'appearance'
              ? <span className="settings-footnote">外观设置立即生效</span>
              : <><button className="text-button" disabled={saving || clearingCookies} onClick={() => { setFields(defaultSettings); setProxy(defaultBrowserProxy); setNotice('') }}><RotateCcw size={14} />恢复默认</button><button className="text-button" disabled={saving || clearingCookies} onClick={() => { setFields(settings); setProxy(savedProxy); setNotice('') }}>撤销修改</button><span /><button className="secondary-button" disabled={busy || clearingCookies || !canRestart} onClick={onRestart}>重启模型</button><button className="primary-button" disabled={saving || clearingCookies} onClick={() => void save()}>保存设置</button></>}
          </div>
        </div>
      </div>
    </main>
  )
}
