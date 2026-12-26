import { useEffect, useState } from 'react'
import { Boxes, ChevronDown, Download, FolderOpen, HardDrive, Search, Trash2 } from 'lucide-react'
import { PageTabs } from './PageTabs'
import { DismissibleAlert } from '../DismissibleAlert'
import { chooseDirectory, chooseFile, controlDownload, discoverModels, downloadEngine, downloadTasks, enqueueDownload, previewModelRemoval, projectorForModel, registerModel, removeModel, setModelProjector } from '../backend'
import type { Connection, DownloadTask, LocalModel, ModelRepo } from '../backend'
import { networkOptions } from '../settings'
import type { AppSettings, Engine } from '../settings'
import { displayPath, samePath } from '../paths'

type ModelTab = 'library' | 'discover' | 'downloads'
type Model = { name: string; size: string; quant: string; vision: boolean; repo: string }

const recommendations: Record<Engine, Model[]> = {
  'llama-server': [
    { name: 'Qwen3 8B', size: '4.61 GB', quant: 'Q4_0', vision: false, repo: 'Mungert/Qwen3-8B-GGUF' },
    { name: 'Qwen3.5 9B', size: '5.38 GB', quant: 'Q4_0', vision: true, repo: 'unsloth/Qwen3.5-9B-GGUF' },
    { name: 'Qwen3-VL 8B Instruct', size: '5.03 GB', quant: 'Q4_K_M', vision: true, repo: 'Qwen/Qwen3-VL-8B-Instruct-GGUF' },
  ],
  Strata: [
    { name: 'Qwen4 35B A3B', size: '含 PLE 组件', quant: 'Compact / Balanced / Ultra', vision: false, repo: 'strata-engine/Qwen4-35B-A3B-Strata' },
  ],
}

const tabs: { id: ModelTab; label: string }[] = [
  { id: 'library', label: '我的模型' },
  { id: 'discover', label: '发现模型' },
  { id: 'downloads', label: '下载任务' },
]

export function ModelsPage({ hidden, onNetwork, onEngine, onInstalling, connection, port, onPort, onConnect, connecting, loadingModelPath, blocked, connectionError, desktop, settings, models, onDismissError, onSaveSettings, onRefresh, onStart, onStop }: {
  hidden: boolean
  onInstalling: (busy: boolean) => void
  onEngine: () => void
  onNetwork: () => void
  connection: Connection | null
  port: string
  onPort: (port: string) => void
  onConnect: () => void
  connecting: boolean
  loadingModelPath: string | null
  blocked: boolean
  connectionError: string
  desktop: boolean
  settings: AppSettings
  models: LocalModel[]
  onDismissError: () => void
  onSaveSettings: (settings: AppSettings) => boolean
  onRefresh: () => void
  onStart: (settings: AppSettings) => void
  onStop: () => void
}) {
  const [tab, setTab] = useState<ModelTab>('library')
  const strata = settings.engine === 'Strata'
  const [provider, setProvider] = useState<'Hugging Face' | 'ModelScope'>(strata ? 'ModelScope' : 'Hugging Face')
  const [query, setQuery] = useState('')
  const [editedDirectory, setDirectory] = useState<string>()
  const [editedEngine, setEngine] = useState<string>()
  const [editingModel, setEditingModel] = useState<string | null>(null)
  const [editedProjector, setProjector] = useState('')
  const directory = editedDirectory ?? settings.modelDirectory
  const engine = editedEngine ?? settings.enginePath
  const [pickerError, setPickerError] = useState('')
  const [results, setResults] = useState<string[]>([])
  const [repo, setRepo] = useState<ModelRepo | null>(null)
  const [catalogStatus, setCatalogStatus] = useState('')
  const [catalogBusy, setCatalogBusy] = useState(false)
  const [projectorIndex, setProjectorIndex] = useState('')
  const [tasks, setTasks] = useState<DownloadTask[]>([])
  const [taskError, setTaskError] = useState('')
  const [engineBusy, setEngineBusy] = useState(false)
  const [removing, setRemoving] = useState(false)
  const selected = (model: LocalModel): AppSettings => ({
    ...settings, modelDirectory: directory, modelPath: model.path, enginePath: engine,
    projectorPath: projectorForModel(model, settings),
  })
  const pick = async (kind: 'engine' | 'projector' | 'directory') => {
    try {
      const value = kind === 'directory' ? await chooseDirectory() : await chooseFile(kind === 'engine' ? 'engine' : strata ? 'strata' : 'model')
      if (!value) return
      if (kind === 'directory') setDirectory(value)
      else if (kind === 'engine') setEngine(value)
      else setProjector(value)
      setPickerError('')
    } catch (error) { setPickerError(String(error)) }
  }
  const launch = (model: LocalModel) => {
    if (connection && !window.confirm('启动所选模型？本应用启动的模型将被停止；外部服务不会被停止。')) return
    onStart(selected(model))
  }
  const addModel = async () => {
    try {
      const path = await chooseFile(strata ? 'strata' : 'model')
      if (!path) return
      await registerModel(path, settings.engine)
      setPickerError('')
      onRefresh()
    } catch (error) { setPickerError(String(error)) }
  }
  const saveProjector = async (model: LocalModel) => {
    try {
      await setModelProjector(model.path, editedProjector)
      if (samePath(settings.modelPath, model.path) && !onSaveSettings({ ...settings, projectorPath: editedProjector })) return
      setEditingModel(null)
      setPickerError('')
      onRefresh()
    } catch (error) { setPickerError(String(error)) }
  }
  useEffect(() => {
    if (hidden || tab !== 'downloads' || !desktop) return
    let active = true
    const refresh = () => void downloadTasks(settings.engine).then(([items, error]) => {
      if (active) { setTasks(items); setTaskError(error) }
    }).catch((error: unknown) => { if (active) setTaskError(String(error)) })
    refresh()
    const timer = window.setInterval(refresh, 1000)
    return () => { active = false; window.clearInterval(timer) }
  }, [hidden, tab, desktop, settings.engine])
  const search = async (value = query, source = provider) => {
    setCatalogBusy(true)
    setCatalogStatus('')
    setRepo(null)
    setResults([])
    try {
      const [catalog, status] = await discoverModels(source, value, networkOptions(settings))
      setCatalogStatus(status)
      if ('Details' in catalog) { setRepo(catalog.Details); setProjectorIndex('') }
      else {
        setResults(catalog.Results[1])
        if (!catalog.Results[1].length) setCatalogStatus(`${status} · 未找到匹配 ${settings.engine} 的仓库。`)
      }
    } catch (error) { setCatalogStatus(String(error)) }
    finally { setCatalogBusy(false) }
  }
  const queue = async (variant: number) => {
    if (!repo) return
    const files = [...repo.variants[variant], ...(projectorIndex ? [repo.projectors[Number(projectorIndex) - 1]] : [])]
    const total = files.reduce((sum, file) => sum + file.size, 0)
    if (!window.confirm(`${settings.engine} · 下载 ${repo.id} 的 ${files.length} 个文件，共 ${(total / 1073741824).toFixed(2)} GiB？\n${strata ? files.map((file) => file.name).join('\n') + '\n' : ''}目录：${settings.modelDirectory || '应用默认模型目录'}`)) return
    try {
      await enqueueDownload(crypto.randomUUID(), repo, variant, projectorIndex ? Number(projectorIndex) - 1 : null, networkOptions(settings))
      setTab('downloads')
      setTaskError('')
    } catch (error) { setCatalogStatus(String(error)) }
  }
  const control = async (id: string, action: 'pause' | 'cancel' | 'resume' | 'remove') => {
    if (action === 'cancel' && !window.confirm('取消任务并保留已下载的断点文件？')) return
    try {
      await controlDownload(id, action, networkOptions(settings))
      const [items, error] = await downloadTasks(settings.engine)
      setTasks(items)
      setTaskError(error)
      if (action === 'remove') onRefresh()
    } catch (error) { setTaskError(String(error)) }
  }
  const getEngine = async () => {
    if (!window.confirm(`联网下载并安装 llama-server（${settings.backend}）？`)) return
    setEngineBusy(true)
    onInstalling(true)
    setPickerError('')
    try { setEngine(await downloadEngine(settings.backend, networkOptions(settings))) }
    catch (error) { setPickerError(String(error)) }
    finally { setEngineBusy(false); onInstalling(false) }
  }
  const remove = async (path: string) => {
    setRemoving(true)
    setPickerError('')
    try {
      const preview = await previewModelRemoval(path, settings.modelDirectory)
      if (!window.confirm(preview.description.split('\n').map(displayPath).join('\n'))) return
      await removeModel(path, settings.modelDirectory, preview.description)
      if (samePath(settings.modelPath, path)) onSaveSettings({ ...settings, modelPath: '', projectorPath: '' })
      if (editingModel && samePath(editingModel, path)) setEditingModel(null)
      onRefresh()
    } catch (error) { setPickerError(String(error)) }
    finally { setRemoving(false) }
  }

  return (
    <main className="main-panel" hidden={hidden}>
      <header className="section-topbar">
        <div className="topbar-content content-frame">
          <div className="page-title"><Boxes size={16} /><div className="page-title-text"><h1>模型管理 · {settings.engine}</h1><button className="text-button" onClick={onEngine}>切换引擎</button></div></div>
          <span className={`connection-badge ${connection ? 'connected' : ''}`} role="status"><span />{loadingModelPath ? '模型加载中…' : connecting ? '处理中…' : connection ? '已连接' : '未连接'}</span>
        </div>
      </header>
      <div className="page-scroll">
        <div className="page-content content-frame">
          <PageTabs id="models" label="模型管理" tabs={tabs} selected={tab} onSelect={(next) => { setTab(next); if (next === 'library' && desktop) onRefresh() }} />

          <div id="models-panel" role="tabpanel" aria-labelledby={`models-tab-${tab}`} tabIndex={0}>
          {tab === 'library' && <>
            <div className="section-heading">
              <h2>本地模型</h2>
              <div className="action-group">
                {connection && <button className="secondary-button" disabled={connecting || blocked} onClick={onStop}>断开 / 停止</button>}
                <button className="secondary-button" disabled={!desktop} onClick={() => void addModel()}>添加模型</button>
                <button className="secondary-button" disabled={!desktop} onClick={onRefresh}>刷新</button>
              </div>
            </div>
            <DismissibleAlert message={connectionError || pickerError} onDismiss={connectionError ? onDismissError : () => setPickerError('')} />
            {!models.length && <div className="empty-panel compact-empty">
              <div className="empty-icon"><HardDrive size={19} /></div>
              <div><strong>未发现本地模型</strong><span>{strata ? '可添加本地 .strata 文件，或在发现模型中下载配套权重。' : '可添加 GGUF 文件，或在通用配置中选择模型目录。'}</span></div>
            </div>}
            {!!models.length && <div className="model-list">{models.map((model) => <article className="model-card local-model-card" key={model.path}>
              <div className="model-icon"><Boxes size={19} /></div>
              <div className="model-info"><div className="model-name"><strong title={model.name}>{model.name}</strong></div><span>{(model.size / 1073741824).toFixed(2)} GiB</span><span className="model-path" title={displayPath(model.path)}>{displayPath(model.path)}</span></div>
              <div className="model-actions">
                <button className="model-delete" disabled={!desktop || connecting || blocked || removing} aria-label={`删除模型 ${model.name}`} title="删除模型" onClick={() => void remove(model.path)}><Trash2 size={15} />删除</button>
                <button className="secondary-button" disabled={!desktop || connecting || blocked || removing} onClick={() => launch(model)}>{loadingModelPath === model.path ? '加载中…' : '使用'}</button>
              </div>
              <div className="model-options">
                {strata && <span>Strata · 上下文 {settings.context} · 自动加载 PLE 组件</span>}
                <button className="text-button" aria-expanded={editingModel === model.path} onClick={() => { setEditingModel(editingModel === model.path ? null : model.path); setProjector(projectorForModel(model, settings)); setPickerError('') }}>视觉组件配置</button>
                {editingModel === model.path && <div className="projector-editor">
                  <label className="field-label">视觉组件（可选）<div className="path-field"><input value={displayPath(editedProjector)} onChange={(event) => setProjector(event.target.value)} placeholder={strata ? '选择 Vision .strata，留空沿用预设' : '留空以自动关联下载的组件'} /><button className="secondary-button" disabled={!desktop} onClick={() => void pick('projector')}><FolderOpen size={15} />浏览</button></div></label>
                  {strata && <span>保存后重新加载主模型生效。</span>}
                  <button className="secondary-button" disabled={!desktop} onClick={() => void saveProjector(model)}>保存组件</button>
                  {pickerError && <p className="connection-error projector-error" role="alert">{pickerError}</p>}
                </div>}
              </div>
            </article>)}</div>}
            {!strata && !connection && <details className="surface-card expandable-card connection-card">
              <summary><span>连接已有服务</span><ChevronDown size={16} /></summary>
              <div className="connection-controls">
                <span className="service-host">127.0.0.1</span><span className="service-colon">:</span>
                <input id="service-port" aria-label="服务端口" type="number" min="1" max="65535" value={port} onChange={(event) => onPort(event.target.value)} placeholder="端口" disabled={!desktop || connecting || blocked} />
                <button className="secondary-button" disabled={!desktop || connecting || blocked} onClick={onConnect}>{connecting && !loadingModelPath ? '处理中…' : '连接'}</button>
              </div>
              {!desktop && <p className="service-hint">请在桌面程序中连接本地模型服务。</p>}
            </details>}
            <details className="surface-card expandable-card location-card">
              <summary><span>通用配置</span><ChevronDown size={16} /></summary>
              <div className="field-label"><label htmlFor="model-directory">通用目录</label><div className="path-field"><input id="model-directory" value={displayPath(directory)} onChange={(event) => setDirectory(event.target.value)} placeholder="默认模型目录" /><button className="secondary-button" disabled={!desktop} onClick={() => void pick('directory')}><FolderOpen size={15} />浏览</button></div></div>
              {settings.engine === 'llama-server' ? <>
                <div className="field-label"><label htmlFor="engine-path">llama-server 引擎文件</label><div className="path-field"><input id="engine-path" value={displayPath(engine)} onChange={(event) => setEngine(event.target.value)} placeholder="选择 llama-server.exe" /><button className="secondary-button" disabled={!desktop} onClick={() => void pick('engine')}><FolderOpen size={15} />浏览</button></div></div>
                <button className="secondary-button" disabled={!desktop || engineBusy} onClick={() => void getEngine()}>{engineBusy ? '下载引擎中…' : `下载 llama-server（${settings.backend}）`}</button>
              </> : <p className="service-hint">Strata 优先使用离线包内的运行环境，否则使用本机预设。</p>}
              {pickerError && <p className="connection-error" role="alert">{pickerError}</p>}
              <div className="card-actions"><button className="secondary-button" onClick={() => onSaveSettings({ ...settings, modelDirectory: directory, enginePath: engine })}>保存配置</button></div>
            </details>
          </>}

          {tab === 'discover' && <>
            <section className="surface-card discovery-card">
              <div className="section-heading"><h2>发现模型</h2><button className="text-button" onClick={onNetwork}>网络与镜像</button></div>
              <div className="segmented provider-switch" aria-label="模型来源">
                {(['Hugging Face', 'ModelScope'] as const).map((item) => <button key={item} disabled={catalogBusy} className={provider === item ? 'selected' : ''} aria-pressed={provider === item} onClick={() => { setProvider(item); setRepo(null); setResults([]); setCatalogStatus('') }}>{item}</button>)}
              </div>
              <div className="search-field"><Search size={17} /><input value={query} onChange={(event) => setQuery(event.target.value)} aria-label="搜索模型" placeholder="搜索模型名称或输入仓库地址" onKeyDown={(event) => { if (event.key === 'Enter' && !event.nativeEvent.isComposing && query.trim()) void search() }} /><button className="primary-button" disabled={!desktop || catalogBusy || !query.trim()} onClick={() => void search()}>{catalogBusy ? '搜索中…' : '搜索'}</button></div>
            </section>
            {strata && <p className="settings-note">请自行选择 .strata 主模型，列表可能包含 MTP、Vision 等辅助文件。下载包含同目录 PLE 组件（优先 Q4），不含引擎和分词器。可使用 x64 离线包或本机 Strata q4-lite 预设。</p>}
            {!catalogBusy && !catalogStatus && !repo && !results.length && <details className="recommendations" open>
              <summary><span>推荐模型</span><ChevronDown size={16} /></summary>
              <div className="model-list">{recommendations[settings.engine].map((model) => <article className="model-card" key={model.name}>
                <div className="model-icon"><Boxes size={19} /></div>
                <div className="model-info"><div className="model-name"><strong>{model.name}</strong><span className="model-tag">{model.vision ? '图文候选' : '文本'}</span></div><span>{model.quant} <i /> {model.size}</span></div>
                <button className="secondary-button" disabled={!desktop || catalogBusy} onClick={() => { setQuery(model.repo); void search(model.repo) }}>查看版本</button>
              </article>)}</div>
            </details>}
            {catalogStatus && <p className="catalog-status" role="status">{catalogStatus}</p>}
            {!!results.length && <div className="model-list">{results.map((id) => <article className="model-card" key={id}><div className="model-info"><strong>{id}</strong></div><button className="secondary-button" disabled={catalogBusy} onClick={() => { setQuery(id); void search(id) }}>查看版本</button></article>)}</div>}
            {repo && <>
              <div className="section-heading"><div><h2>{repo.id}</h2><p>版本 {repo.revision.slice(0, 12)} · 下载前请核对模型许可与来源</p></div></div>
              {!!repo.projectors.length && <label className="field-label projector-select">视觉组件（可选）<select value={projectorIndex} onChange={(event) => setProjectorIndex(event.target.value)}><option value="">不下载视觉组件</option>{repo.projectors.map((item, index) => <option value={index + 1} key={item.name}>{item.name} · {(item.size / 1073741824).toFixed(2)} GiB</option>)}</select></label>}
              <div className="model-list">{repo.variants.map((files, index) => <article className="model-card" key={files[0].name}>
                <div className="model-info"><strong title={files.map((file) => file.name).join('\n')}>{files[0].name}</strong><span>{(files.reduce((sum, file) => sum + file.size, 0) / 1073741824).toFixed(2)} GiB{strata ? ` · 含 ${files[1].name}` : files.length > 1 ? ` · ${files.length} 个分片` : ''}</span></div>
                <button className="secondary-button" onClick={() => void queue(index)}>下载</button>
              </article>)}</div>
              {repo.skipped > 0 && <p className="catalog-status">已跳过 {repo.skipped} 个缺少校验信息或不完整的文件。</p>}
            </>}
          </>}

          {tab === 'downloads' && <>
            <div className="section-heading"><div><h2>下载任务</h2><p>仅显示 {settings.engine} 的任务。切换引擎前请暂停正在下载和排队的任务。</p></div></div>
            {taskError && <p className="connection-error" role="alert">{taskError}</p>}
            {!tasks.length && <div className="empty-panel centered-empty"><div className="empty-icon"><Download size={20} /></div><strong>暂无下载任务</strong><span>在发现模型中选择版本下载。</span></div>}
            {!!tasks.length && <div className="model-list">{tasks.map((task) => <article className="download-card surface-card" key={task.id}>
              <div className="model-info"><strong>{task.plan.id} · {task.plan.files[0]?.name}</strong><span>{({ queued: '排队中', running: '下载中', pausing: '暂停中', cancelling: '取消中', paused: '已暂停', cancelled: '已取消', completed: '已完成', error: '失败' } as Record<string, string>)[task.state] ?? task.state}</span><span>{task.message}</span></div>
              <div className="model-actions">
                {['running', 'queued'].includes(task.state) && <button className="secondary-button" onClick={() => void control(task.id, 'pause')}>暂停</button>}
                {['running', 'queued', 'paused', 'error'].includes(task.state) && <button className="secondary-button" onClick={() => void control(task.id, 'cancel')}>取消</button>}
                {['paused', 'cancelled', 'error'].includes(task.state) && <button className="secondary-button" onClick={() => void control(task.id, 'resume')}>继续</button>}
                {['paused', 'cancelled', 'error', 'completed'].includes(task.state) && <button className="secondary-button" onClick={() => void control(task.id, 'remove')}>移除记录</button>}
              </div>
            </article>)}</div>}
          </>}
          </div>
        </div>
      </div>
    </main>
  )
}
