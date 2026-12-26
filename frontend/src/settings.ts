import { isStrata } from './paths'

export const engines = ['llama-server', 'Strata'] as const
export type Engine = typeof engines[number]

export function modelEngine(path: string): Engine {
  return isStrata(path) ? 'Strata' : 'llama-server'
}

export type AppSettings = {
  engine: Engine;
  temperature: string; topP: string; maxTokens: string; context: string; threads: string; layers: string;
  backend: 'CPU' | 'OpenCL' | 'Vulkan'; modelProxy: string; mirrors: string;
  proxyMode: '全部直连' | '仅元数据' | '全部使用代理' | '自动尝试';
  route: '自动选择' | '仅官方' | '仅镜像' | '仅自定义';
  browserReadChars: string;
  imageDirectory: string; imageSteps: string; imageSize: string;
  imageModel: string; imageEncoder: string; imageVae: string; imageLora: string;
  enginePath: string; modelPath: string; projectorPath: string; modelDirectory: string;
}

export const defaultSettings: AppSettings = {
  engine: 'llama-server',
  temperature: '0', topP: '0.95', maxTokens: '512', context: '4096', threads: '4', layers: '0',
  backend: 'CPU', modelProxy: '', mirrors: '', proxyMode: '全部直连', route: '自动选择',
  browserReadChars: '800',
  imageDirectory: '', imageSteps: '24', imageSize: '512',
  imageModel: '', imageEncoder: '', imageVae: '', imageLora: '',
  enginePath: '', modelPath: '', projectorPath: '', modelDirectory: '',
}

export const SETTINGS_KEY = 'lite-assistant.settings.v1'

const profileKey = (engine: Engine) => `${SETTINGS_KEY}.${engine}`

export function saveEngineProfile(settings: AppSettings) {
  const { modelPath, modelDirectory, projectorPath, context, maxTokens } = settings
  localStorage.setItem(profileKey(settings.engine), JSON.stringify({ modelPath, modelDirectory, projectorPath, context, maxTokens }))
}

export function switchEngine(settings: AppSettings, engine: Engine): AppSettings {
  const saved = localStorage.getItem(profileKey(engine))
  const next = { ...settings, engine }
  const profile: unknown = saved ? JSON.parse(saved) : defaultSettings
  if (!profile || typeof profile !== 'object') throw new Error('引擎配置格式无效')
  for (const key of ['modelPath', 'modelDirectory', 'projectorPath', 'context', 'maxTokens'] as const) {
    const value: unknown = Reflect.get(profile, key)
    if (typeof value !== 'string') throw new Error('引擎配置格式无效')
    next[key] = value
  }
  if (next.modelPath && modelEngine(next.modelPath) !== engine) throw new Error('引擎配置与模型不匹配')
  return next
}

export function loadSettings(): AppSettings {
  const saved = localStorage.getItem(SETTINGS_KEY)
  if (!saved) return { ...defaultSettings }
  const value: unknown = JSON.parse(saved)
  if (typeof value !== 'object' || value === null) throw new Error('设置格式无效')
  const settings = { ...defaultSettings }
  for (const key of Object.keys(defaultSettings)) {
    const item: unknown = Reflect.get(value, key)
    if ((key === 'browserReadChars' || key === 'engine' || key.startsWith('image')) && item === undefined) continue
    if (typeof item !== 'string') throw new Error('设置格式无效')
    Reflect.set(settings, key, item)
  }
  if (!engines.includes(settings.engine) ||
      !['CPU', 'OpenCL', 'Vulkan'].includes(settings.backend) ||
      !['全部直连', '仅元数据', '全部使用代理', '自动尝试'].includes(settings.proxyMode) ||
      !['自动选择', '仅官方', '仅镜像', '仅自定义'].includes(settings.route)) {
    throw new Error('设置选项无效')
  }
  if (settings.modelPath && modelEngine(settings.modelPath) !== settings.engine) {
    settings.modelPath = ''
    settings.projectorPath = ''
  }
  const error = validateSettings(settings)
  if (error) throw new Error(error)
  return settings
}

export function validateSettings(settings: AppSettings): string | null {
  if (Number(settings.imageSize) % 32 !== 0) return '画图边长必须是 32 的倍数。'
  if (settings.engine === 'Strata' && !['4096', '8192'].includes(settings.context)) return 'Strata 需要选择 4096 或 8192 上下文预设。'
  const fields: [string, string, number, number, boolean][] = [
    ['温度', settings.temperature, 0, 2, false], ['Top P', settings.topP, 0.01, 1, false],
    ['回复上限', settings.maxTokens, 1, 65536, true], ['上下文', settings.context, 512, 1048576, true],
    ['CPU 线程', settings.threads, 1, 256, true], ['GPU 层数', settings.layers, 0, 999, true],
    ['网页正文分段字数', settings.browserReadChars, 800, 10000, true],
    ['画图步数', settings.imageSteps, 1, 60, true], ['画图边长', settings.imageSize, 256, 1024, true],
  ]
  for (const [label, value, min, max, integer] of fields) {
    const number = Number(value)
    if (!value.trim() || !Number.isFinite(number) || number < min || number > max || (integer && !Number.isInteger(number))) {
      return `${label}必须是 ${min} 到 ${max} 之间的${integer ? '整数' : '数字'}。`
    }
    if (Number(settings.maxTokens) >= Number(settings.context)) return '回复上限必须小于上下文长度。'
  }
  if (settings.modelProxy.trim()) {
    try {
      const url = new URL(settings.modelProxy.trim())
      if (!['http:', 'https:'].includes(url.protocol) || url.username || url.password || url.pathname !== '/' || url.search || url.hash || url.port === '0') return '模型代理必须是不含凭据或路径的 HTTP(S) 地址。'
    } catch { return '模型代理地址无效。' }
  }
  const mirrors = settings.mirrors.split(';').map((item) => item.trim()).filter(Boolean)
  if (settings.route === '仅自定义' && !mirrors.length) return '请填写自定义镜像地址。'
  if (mirrors.length > 8) return '最多配置 8 个镜像。'
  for (const mirror of mirrors) {
    try {
      const url = new URL(mirror)
      if (url.protocol !== 'https:' || url.username || url.password || url.search || url.hash || url.port === '0' || url.hostname.toLowerCase().replace(/\.$/, '') === 'huggingface.co') return '镜像必须是不含凭据的 HTTPS 地址，官方站点请用线路选项。'
    } catch { return '镜像地址无效。' }
  }
  return null
}

export function networkOptions(settings: AppSettings) {
  return { engine: settings.engine, modelProxy: settings.modelProxy, proxyMode: settings.proxyMode, route: settings.route, mirrors: settings.mirrors, modelDirectory: settings.modelDirectory }
}
