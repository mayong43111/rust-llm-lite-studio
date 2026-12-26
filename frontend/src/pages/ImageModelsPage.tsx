import { useEffect, useState } from 'react'
import { ImageIcon } from 'lucide-react'
import { chooseDirectory, chooseFile, desktopAvailable } from '../backend'
import { downloadImageBundle, imageDefaults, pauseImageDownload } from '../image'
import { networkOptions, validateSettings, type AppSettings } from '../settings'
import { DismissibleAlert } from '../DismissibleAlert'

const components = [
  ['imageModel', '主模型 · 可选 2.1 社区版'],
  ['imageEncoder', '文本及视觉编码器 · Qwen3-VL'],
  ['imageVae', 'VAE · Qwen Image 2.1'],
  ['imageLora', 'LoRA · 可选一个，强度 1.0'],
] as const

export function ImageModelsPage({ hidden, settings, busy, onSave }: {
  hidden: boolean; settings: AppSettings; busy: boolean; onSave: (value: AppSettings) => boolean
}) {
  const [fields, setFields] = useState<Partial<AppSettings>>({})
  const [defaults, setDefaults] = useState<[string, string[], boolean]>()
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const [downloading, setDownloading] = useState(false)
  const current = { ...settings, ...fields }
  const directory = current.imageDirectory.trim() || defaults?.[0] || ''
  useEffect(() => {
    if (!hidden && desktopAvailable) void imageDefaults().then(setDefaults).catch((e) => setError(String(e)))
  }, [hidden])

  function change(key: keyof AppSettings, value: string) {
    setFields((prev) => ({ ...prev, [key]: value }))
    setNotice('')
    setError('')
  }

  async function pick(key: 'imageDirectory' | typeof components[number][0]) {
    try {
      const path = await (key === 'imageDirectory' ? chooseDirectory() : chooseFile(key === 'imageLora' ? 'lora' : 'image'))
      if (path) change(key, path)
    } catch (e) { setError(String(e)) }
  }

  async function download() {
    if (!window.confirm(`下载或校验 Qwen Image 2.1 INT8 主模型、编码器和 VAE（约 16.1 GiB）？\n${directory}\n不会覆盖已有权重。`)) return
    setDownloading(true)
    setError('')
    setNotice('正在检查绘图组件…')
    try {
      await downloadImageBundle(directory, networkOptions(settings), setNotice)
      setNotice('三项标准权重已通过 SHA-256 校验。使用标准包请清空自定义路径并保存。')
    } catch (e) { setNotice(''); setError(String(e)) }
    finally { setDownloading(false) }
  }

  function save() {
    const invalid = validateSettings(current)
    if (invalid) { setError(invalid); return }
    if (!onSave(current)) { setError('无法保存绘图模型配置。'); return }
    setFields({})
    setError('')
    setNotice('已保存，下次画图时生效。')
  }

  return <main className="main-panel" hidden={hidden}>
    <header className="section-topbar"><div className="topbar-content content-frame">
      <div className="page-title"><ImageIcon size={16} /><span>绘图模型 · Qwen Image 2.1</span></div>
      <button className="primary-button" disabled={busy || downloading} onClick={save}>保存配置</button>
    </div></header>
    <div className="page-scroll"><div className="page-content content-frame">
      <DismissibleAlert message={error} onDismiss={() => setError('')} />
      {notice && <div role="status" className="settings-note">{notice}</div>}
      <section className="settings-group">
        <div className="section-heading"><div><h2>标准组件包 · INT8</h2><p>独立 stable-diffusion.cpp 引擎{defaults && (defaults[2] ? '已安装' : '未安装，请将 sd-server.exe 与 DLL 放入 runtime\\sd')}。优先复用本地绘图服务，兼容 sd-cli.exe。下载使用设置中的代理与镜像。</p></div></div>
        <div className="surface-card">
          <div className="projector-editor">
            <label className="field-label">模型根目录<input disabled={downloading} value={current.imageDirectory} placeholder={defaults?.[0]} onChange={(e) => change('imageDirectory', e.target.value)} /></label>
            <button className="secondary-button" disabled={downloading} onClick={() => void pick('imageDirectory')}>选择目录</button>
            {downloading ? <button className="secondary-button" onClick={() => void pauseImageDownload().catch((e) => setError(String(e)))}>暂停</button>
              : <button className="secondary-button" disabled={!directory || busy} onClick={() => void download()}>下载 / 校验整套 · 16.1 GiB</button>}
          </div>
        </div>
      </section>
      <section className="settings-group">
        <div className="section-heading"><div><h2>组件选择</h2><p>仅用于 Qwen Image 2.1。留空使用标准路径，社区组件需与本架构兼容。</p></div></div>
        <div className="surface-card">
          {components.map(([key, label], index) => <div className="projector-editor" key={key}>
            <label className="field-label">{label}<input value={current[key]} placeholder={key === 'imageLora' ? '不启用' : defaults?.[1][index]} onChange={(e) => change(key, e.target.value)} /></label>
            <button className="secondary-button" onClick={() => void pick(key)}>浏览</button>
            <button className="text-button" disabled={!current[key]} onClick={() => change(key, '')}>清空</button>
          </div>)}
          <div className="projector-editor">
            <label className="field-label">画图边长（32 的倍数）<input type="number" min={256} max={1024} step={32} value={current.imageSize} onChange={(e) => change('imageSize', e.target.value)} /></label>
            <label className="field-label">步数（标准版建议 24–40）<input type="number" min={1} max={60} value={current.imageSteps} onChange={(e) => change('imageSteps', e.target.value)} /></label>
          </div>
        </div>
      </section>
    </div></div>
  </main>
}
