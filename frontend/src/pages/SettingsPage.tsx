import { useState } from 'react'
import { RotateCcw, Settings2 } from 'lucide-react'
import { PageTabs } from './PageTabs'
import { desktopAvailable, testModelRoutes } from '../backend'
import type { Connection } from '../backend'
import { defaultSettings, networkOptions, validateSettings } from '../settings'
import type { AppSettings } from '../settings'
import { displayPath } from '../paths'

export type SettingsSection = 'runtime' | 'inference' | 'network' | 'appearance'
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
  const [loadedSettings, setLoadedSettings] = useState(settings)
  const [notice, setNotice] = useState('')
  const [routeResult, setRouteResult] = useState('')
  const [testingRoutes, setTestingRoutes] = useState(false)
  if (settings !== loadedSettings) {
    setLoadedSettings(settings)
    setFields(settings)
  }
  const set = <K extends keyof AppSettings>(key: K, value: AppSettings[K]) => { setNotice(''); setFields((current) => ({ ...current, [key]: value })) }
  const numberField = (label: string, key: 'temperature' | 'topP' | 'maxTokens' | 'context' | 'threads' | 'layers', min: number, max: number, step: number) =>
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
                      ['运行引擎', activeSettings?.enginePath ?? '—'],
                      ['视觉组件', activeSettings?.projectorPath || (connection?.vision ? '已启用' : '—')],
                      ['上下文', activeSettings?.context ?? '—'],
                    ].map(([label, value]) => <div key={label}><span>{label}</span><strong title={displayPath(value)}>{displayPath(value)}</strong></div>)}</div></div>
                  </section>
                  <section className="settings-group"><div className="section-heading"><h2>下次启动</h2></div><div className="surface-card runtime-card"><div className="info-list">{[['模型权重', settings.modelPath], ['运行引擎', settings.enginePath], ['推理后端', settings.backend]].map(([label, value]) => <div key={label}><span>{label}</span><strong title={displayPath(value)}>{displayPath(value) || '—'}</strong></div>)}</div></div></section>
                </>}
                {section === 'inference' && <>
                  <section className="settings-group"><div className="section-heading"><div><h2>推理参数</h2><p>保存后用于下一条消息。</p></div></div><div className="surface-card"><div className="parameter-list">{numberField('温度', 'temperature', 0, 2, 0.01)}{numberField('Top P', 'topP', 0.01, 1, 0.01)}{numberField('回复上限', 'maxTokens', 1, 65536, 1)}</div></div></section>
                  <section className="settings-group"><div className="section-heading"><div><h2>引擎启动参数</h2><p>更改后需重启模型才能生效。</p></div></div>
                    <div className="surface-card">
                      <div className="backend-row"><span>推理后端</span><div className="segmented">{(['CPU', 'OpenCL', 'Vulkan'] as const).map((item) => <button key={item} className={fields.backend === item ? 'selected' : ''} aria-pressed={fields.backend === item} onClick={() => set('backend', item)}>{item}</button>)}</div></div>
                      <div className="parameter-list">{numberField('上下文', 'context', 512, 1048576, 512)}{numberField('CPU 线程', 'threads', 1, 256, 1)}{fields.backend !== 'CPU' && numberField('GPU 层数', 'layers', 0, 999, 1)}</div>
                    </div>
                  </section>
                </>}
                {section === 'network' && <>
                  <div className="settings-note">普通对话离线运行；Agent 网页搜索会在您审批后联网。</div>
                  <section className="settings-group"><div className="section-heading"><div><h2>网络代理</h2><p>用于模型搜索和下载，留空直连。</p></div></div>
                    <div className="surface-card">
                      <div className="network-proxy-fields"><label className="field-label">模型代理<input value={fields.modelProxy} onChange={(event) => set('modelProxy', event.target.value)} placeholder="留空直连" /></label></div>
                      <div className="field-label">模型代理策略<div className="option-grid">{(['全部直连', '仅元数据', '全部使用代理', '自动尝试'] as const).map((item) => <button key={item} className={fields.proxyMode === item ? 'selected' : ''} aria-pressed={fields.proxyMode === item} onClick={() => set('proxyMode', item)}>{item}</button>)}</div></div>
                    </div>
                  </section>
                  <section className="settings-group"><div className="section-heading"><div><h2>Agent 网页搜索</h2><p>每次搜索都需要审批，搜索词会发送至选定服务。</p></div></div>
                    <div className="surface-card">
                      <div className="field-label">搜索服务<div className="option-grid">{(['Bing', 'DuckDuckGo', 'SearXNG'] as const).map((item) => <button key={item} className={fields.searchProvider === item ? 'selected' : ''} aria-pressed={fields.searchProvider === item} onClick={() => set('searchProvider', item)}>{item === 'Bing' ? 'Bing 中国' : item}</button>)}</div></div>
                      {fields.searchProvider === 'SearXNG' && <label className="field-label">SearXNG 搜索地址<input value={fields.customSearchUrl} onChange={(event) => set('customSearchUrl', event.target.value)} placeholder="https://search.example.org/search" /></label>}
                      <label className="field-label">网页搜索代理<input value={fields.searchProxy} onChange={(event) => set('searchProxy', event.target.value)} placeholder="留空直连" /></label>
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
                        void testModelRoutes(networkOptions(fields)).then(setRouteResult).catch((failure: unknown) => setRouteResult(String(failure))).finally(() => setTestingRoutes(false))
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
              : <><button className="text-button" onClick={() => { setFields(defaultSettings); setNotice('') }}><RotateCcw size={14} />恢复默认</button><button className="text-button" onClick={() => { setFields(settings); setNotice('') }}>撤销修改</button><span /><button className="secondary-button" disabled={busy || !settings.modelPath || !settings.enginePath} onClick={onRestart}>重启模型</button><button className="primary-button" onClick={() => { const error = validateSettings(fields); if (error) setNotice(error); else if (onSave(fields)) setNotice('设置已保存'); else setNotice('无法保存设置，请检查本地存储。') }}>保存设置</button></>}
          </div>
        </div>
      </div>
    </main>
  )
}
