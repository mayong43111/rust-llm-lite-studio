export type AppSettings = {
  temperature: string; topP: string; maxTokens: string; context: string; threads: string; layers: string;
  backend: 'CPU' | 'OpenCL' | 'Vulkan'; searchProxy: string; modelProxy: string; mirrors: string;
  proxyMode: '全部直连' | '仅元数据' | '全部使用代理' | '自动尝试';
  route: '自动选择' | '仅官方' | '仅镜像' | '仅自定义';
  enginePath: string; modelPath: string; projectorPath: string; modelDirectory: string;
  searchProvider: 'Bing' | 'DuckDuckGo' | 'SearXNG'; customSearchUrl: string;
}

export const defaultSettings: AppSettings = {
  temperature: '0', topP: '0.95', maxTokens: '512', context: '4096', threads: '4', layers: '0',
  backend: 'CPU', searchProxy: '', modelProxy: '', mirrors: '', proxyMode: '全部直连', route: '自动选择',
  enginePath: '', modelPath: '', projectorPath: '', modelDirectory: '',
  searchProvider: 'Bing', customSearchUrl: '',
}

export const SETTINGS_KEY = 'lite-assistant.settings.v1'

export function loadSettings(): AppSettings {
  const saved = localStorage.getItem(SETTINGS_KEY)
  if (!saved) return { ...defaultSettings }
  const value: unknown = JSON.parse(saved)
  if (typeof value !== 'object' || value === null ||
      Object.keys(defaultSettings).some((key) => !(key in value) && !['searchProvider', 'customSearchUrl'].includes(key)) ||
      Object.values(value).some((item) => typeof item !== 'string')) {
    throw new Error('设置格式无效')
  }
  const settings = { ...defaultSettings, ...value }
  if (!['CPU', 'OpenCL', 'Vulkan'].includes(settings.backend) ||
      !['全部直连', '仅元数据', '全部使用代理', '自动尝试'].includes(settings.proxyMode) ||
      !['自动选择', '仅官方', '仅镜像', '仅自定义'].includes(settings.route) ||
      !['Bing', 'DuckDuckGo', 'SearXNG'].includes(settings.searchProvider)) {
    throw new Error('设置选项无效')
  }
  const error = validateSettings(settings)
  if (error) throw new Error(error)
  return settings
}

export function validateSettings(settings: AppSettings): string | null {
  const fields: [string, string, number, number, boolean][] = [
    ['温度', settings.temperature, 0, 2, false], ['Top P', settings.topP, 0.01, 1, false],
    ['回复上限', settings.maxTokens, 1, 65536, true], ['上下文', settings.context, 512, 1048576, true],
    ['CPU 线程', settings.threads, 1, 256, true], ['GPU 层数', settings.layers, 0, 999, true],
  ]
  for (const [label, value, min, max, integer] of fields) {
    const number = Number(value)
    if (!value.trim() || !Number.isFinite(number) || number < min || number > max || (integer && !Number.isInteger(number))) {
      return `${label}必须是 ${min} 到 ${max} 之间的${integer ? '整数' : '数字'}。`
    }
    if (Number(settings.maxTokens) >= Number(settings.context)) return '回复上限必须小于上下文长度。'
  }
  for (const [label, value] of [['模型代理', settings.modelProxy], ['网页搜索代理', settings.searchProxy]]) {
    if (!value.trim()) continue
    try {
      const url = new URL(value.trim())
      if (!['http:', 'https:'].includes(url.protocol) || url.username || url.password || url.pathname !== '/' || url.search || url.hash || url.port === '0') return `${label}必须是不含凭据或路径的 HTTP(S) 地址。`
    } catch { return `${label}地址无效。` }
  }
  if (settings.searchProvider === 'SearXNG') {
    try {
      const url = new URL(settings.customSearchUrl.trim())
      const local = ['localhost', '127.0.0.1', '[::1]'].includes(url.hostname)
      if (!(url.protocol === 'https:' || url.protocol === 'http:' && local) || url.username || url.password || url.search || url.hash) return '自定义搜索服务须为不含凭据和参数的 HTTPS 地址，或本机 HTTP 地址。'
    } catch { return '请填写有效的自定义搜索服务地址。' }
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
  return { modelProxy: settings.modelProxy, proxyMode: settings.proxyMode, route: settings.route, mirrors: settings.mirrors, modelDirectory: settings.modelDirectory }
}

export function searchOptions(settings: AppSettings) {
  return { provider: settings.searchProvider, customUrl: settings.customSearchUrl, proxy: settings.searchProxy }
}
