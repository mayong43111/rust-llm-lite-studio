import { Channel, invoke, isTauri } from '@tauri-apps/api/core'
import { samePath } from './paths'
import type { Engine } from './settings'

export type Connection = { port: number; model: string; vision: boolean }
export type ChatInput = { role: 'user' | 'assistant'; content: string; images?: string[] }
export type InferenceOptions = { temperature: number; topP: number; maxTokens: number }

export type Library = { id: string; name: string; folder: string; files: string[]; warnings: string[]; revision: string }
export type WikiPage = { title: string; markdown: string; first: number; last: number; edit?: { sources: string[] } }
export type Evidence = { file: string; part: number; text: string }
type KnowledgeEvent = { type: 'progress' | 'delta'; text: string } | { type: 'sources'; sources: Evidence[] }

export const knowledgeList = () => invoke<Library[]>('knowledge_list')
export const knowledgeImport = (name: string, id?: string) => invoke<Library | null>('knowledge_import', { name, id })
export const knowledgeEdit = (id: string, name: string, changeFolder: boolean) => invoke<Library | null>('knowledge_edit', { id, name, changeFolder })
export const knowledgeDelete = (id: string) => invoke<boolean>('knowledge_delete', { id })
export const knowledgeSavePage = (id: string, revision: string, page: number, title: string, markdown: string) =>
  invoke<WikiPage>('knowledge_save_page', { id, revision, page, title, markdown })
export const knowledgeRead = (id: string, file?: number) => invoke<WikiPage[]>('knowledge_read', { id, file })

export function knowledgeGenerate(id: string, requestId: string, progress: (text: string) => void) {
  const channel = new Channel<KnowledgeEvent>()
  channel.onmessage = (event) => { if (event.type === 'progress') progress(event.text) }
  return invoke<'completed' | 'cancelled'>('knowledge_generate', { id, requestId, onEvent: channel })
}

export function knowledgeChat(id: string, requestId: string, messages: ChatInput[], options: InferenceOptions, onEvent: (event: KnowledgeEvent) => void) {
  const channel = new Channel<KnowledgeEvent>()
  channel.onmessage = onEvent
  return invoke<'completed' | 'cancelled'>('knowledge_chat', { id, requestId, messages, options, onEvent: channel })
}
export type StartOptions = { engine: Engine; enginePath: string; modelPath: string; projectorPath: string; backend: 'CPU' | 'OpenCL' | 'Vulkan'; context: number; threads: number; layers: number }
export type LocalModel = { path: string; name: string; size: number; projectorPath: string | null }
export type NetworkOptions = { engine: Engine; modelProxy: string; proxyMode: string; route: string; mirrors: string; modelDirectory: string }
export type ModelFile = { name: string; size: number; hash: string }
export type ModelRepo = { provider: 'HuggingFace' | 'ModelScope'; id: string; revision: string; variants: ModelFile[][]; projectors: ModelFile[]; skipped: number }
export type Catalog = { Results: [string, string[]] } | { Details: ModelRepo }
export type DownloadTask = { id: string; plan: { id: string; files: ModelFile[] }; state: string; message: string }
export type RemovalPreview = { description: string; hideOnly: boolean }
export type ListContext = { page: string; urls: string[] | null }
export type AgentEvent =
  | { type: 'progress'; text: string }
  | { type: 'listContext'; context: ListContext }
  | { type: 'delta'; text: string }
  | { type: 'usage'; tokens: number | null; speed: number | null }
  | { type: 'approval'; id: string; kind: 'command' | 'browser'; details: string; confirm: boolean }
  | { type: 'toolResult'; id: string; result: string; approved: boolean; success: boolean }

export function projectorForModel(model: LocalModel, settings: { modelPath: string; projectorPath: string }): string {
  return (samePath(model.path, settings.modelPath) && settings.projectorPath) || model.projectorPath || ''
}

export const desktopAvailable = isTauri()

export const confirmChatAction = (message: string) => invoke<boolean>('confirm_chat_action', { message })

export async function captureRegion(): Promise<Blob | null> {
  const png = await invoke<ArrayBuffer>('capture_region')
  return png.byteLength ? new Blob([png], { type: 'image/png' }) : null
}

export function connectLocal(port: number): Promise<Connection> {
  return invoke('connect_local', { port })
}
export const currentConnection = (): Promise<Connection | null> => invoke('current_connection')

export function agentChat(requestId: string, messages: ChatInput[], options: InferenceOptions, browserOpen: boolean, browserScope: string | undefined, listContext: ListContext | undefined, browserReadChars: number, onEvent: (event: AgentEvent) => void): Promise<'completed' | 'cancelled'> {
  const channel = new Channel<AgentEvent>()
  channel.onmessage = onEvent
  return invoke('agent_chat', { requestId, messages, options, browserOpen, browserScope, listContext, browserReadChars, onEvent: channel })
}

export type RegionStatus = { state: 'idle' } | { state: 'picking' } | { state: 'selected'; tag: string; parent: boolean }
export const browserRegion = (action: 'start' | 'status' | 'parent' | 'clear', id: string) =>
  invoke<RegionStatus>('browser_region', { action, id })

export const expandBrowser = () => invoke<void>('browser_expand')
export const clearBrowserCookies = () => invoke<void>('browser_clear_cookies')
export type BrowserProxy = { mode: 'off' | 'all' | 'auto'; address: string; domains: string }
export const browserProxy = () => invoke<BrowserProxy>('browser_proxy')
export const saveBrowserProxy = (config: BrowserProxy) => invoke<void>('save_browser_proxy', { config })
export const navigateBrowser = (op: { action: 'open'; url: string } | { action: 'back' | 'forward' | 'reload' }) =>
  invoke<void>('browser_navigate', { op })

export type BrowserTab = { id: number; url: string; title: string }
export type BrowserEvent =
  | { type: 'state'; tabs: BrowserTab[]; active: number }
  | { type: 'update'; tab: BrowserTab }
  | { type: 'error'; message: string }
export const changeBrowserTab = (action: { action: 'new' } | { action: 'select' | 'close'; id: number }) =>
  invoke<void>('browser_tab', { action })

export function layoutBrowser(rect: DOMRect | null, busy: boolean, onEvent: (event: BrowserEvent) => void) {
  const status = new Channel<BrowserEvent>()
  status.onmessage = onEvent
  const px = (v: number) => Math.round(v * window.devicePixelRatio)
  const bounds = rect && { x: px(rect.x), y: px(rect.y), width: px(rect.width), height: px(rect.height) }
  return invoke<void>('browser_layout', { bounds, busy, status })
}

export const resolveAgentApproval = (requestId: string, approvalId: string, approved: boolean): Promise<void> =>
  invoke('resolve_agent_approval', { requestId, approvalId, approved })

export const defaultEngine = (backend: string, current: string): Promise<string> => invoke('default_engine', { backend, current })
export const chooseFile = (kind: 'engine' | 'model' | 'strata' | 'image' | 'lora'): Promise<string | null> => invoke('choose_file', { kind })
export const chooseDirectory = (): Promise<string | null> => invoke('choose_directory')
export const listModels = (directory: string, engine: Engine): Promise<LocalModel[]> => invoke('list_models', { directory, engine })
export const registerModel = (path: string, engine: Engine, restore = true): Promise<boolean> => invoke('register_model', { path, engine, restore })
export const setModelProjector = (path: string, projector: string): Promise<void> => invoke('set_model_projector', { path, projector })
export const runtimeLog = (engine: Engine): Promise<string> => invoke('runtime_log', { engine })
export const imageLog = (): Promise<string> => invoke('image_log')
export const startModel = (options: StartOptions): Promise<Connection> => invoke('start_model', { options })
export const stopModel = (): Promise<void> => invoke('stop_model')
export const resumeModel = (): Promise<Connection> => invoke('resume_model')

export type DailyStock = { market: string; code: string }
export type DailySection =
  | { kind: 'weather'; location: string }
  | { kind: 'stock'; stocks: DailyStock[] }
  | { kind: 'news'; urls: string[]; topic: string; priority: string; count: number }
export type DailyReport = {
  id: string
  time: number
  pending: DailySection[]
  chapters: {
    title: string
    text: string
    source: string
    entries: { title: string; url: string; detail: string; prices?: { date: string; close: number }[]; interpretation?: string }[]
    warnings: string[]
  }[]
}

export const loadDaily = () => invoke<{ sections: DailySection[]; history: DailyReport[] }>('daily_load')
export const saveDaily = (sections: DailySection[]) => invoke<void>('daily_configure', { sections })
export const deleteDaily = (ids: string[]) => invoke<void>('daily_delete', { ids })
export function generateDaily(requestId: string, resume: string | null, progress: (text: string) => void, onReport: (report: DailyReport) => void) {
  const channel = new Channel<AgentEvent>()
  channel.onmessage = (event) => { if (event.type === 'progress') progress(event.text) }
  const reports = new Channel<DailyReport>()
  reports.onmessage = onReport
  return invoke<DailyReport>('daily_generate', { requestId, resume, onEvent: channel, onReport: reports })
}
export const discoverModels = (source: string, query: string, options: NetworkOptions): Promise<[Catalog, string]> => invoke('discover_models', { source, query, options })
export const testModelRoutes = (options: NetworkOptions): Promise<string> => invoke('test_model_routes', { options })
export const downloadEngine = (backend: string, options: NetworkOptions): Promise<string> => invoke('download_engine', { backend, options })
export const previewModelRemoval = (path: string, directory: string): Promise<RemovalPreview> => invoke('preview_model_removal', { path, directory })
export const removeModel = (path: string, directory: string, expected: string): Promise<RemovalPreview> => invoke('remove_model', { path, directory, expected })
export const downloadTasks = (engine: Engine): Promise<[DownloadTask[], string]> => invoke('download_tasks', { engine })
export const enqueueDownload = (id: string, repo: ModelRepo, variant: number, projector: number | null, options: NetworkOptions): Promise<void> => invoke('enqueue_download', { id, repo, variant, projector, options })
export const controlDownload = (id: string, action: 'pause' | 'cancel' | 'resume' | 'remove', options: NetworkOptions): Promise<void> => invoke('control_download', { id, action, options })

export function stopChat(requestId: string): Promise<boolean> {
  return invoke('stop_chat', { requestId })
}
