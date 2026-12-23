import { Channel, invoke, isTauri } from '@tauri-apps/api/core'
import { samePath } from './paths'

export type Connection = { port: number; model: string; vision: boolean }
export type ChatInput = { role: 'user' | 'assistant'; content: string; images?: string[] }
export type InferenceOptions = { temperature: number; topP: number; maxTokens: number }
export type StartOptions = { enginePath: string; modelPath: string; projectorPath: string; backend: 'CPU' | 'OpenCL' | 'Vulkan'; context: number; threads: number; layers: number }
export type LocalModel = { path: string; name: string; size: number; projectorPath: string | null }
export type NetworkOptions = { modelProxy: string; proxyMode: string; route: string; mirrors: string; modelDirectory: string }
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

export function agentChat(requestId: string, messages: ChatInput[], options: InferenceOptions, browserOpen: boolean, browserScope: string | undefined, listContext: ListContext | undefined, onEvent: (event: AgentEvent) => void): Promise<'completed' | 'cancelled'> {
  const channel = new Channel<AgentEvent>()
  channel.onmessage = onEvent
  return invoke('agent_chat', { requestId, messages, options, browserOpen, browserScope, listContext, onEvent: channel })
}

export type RegionStatus = { state: 'idle' } | { state: 'picking' } | { state: 'selected'; tag: string; parent: boolean }
export const browserRegion = (action: 'start' | 'status' | 'parent' | 'clear', id: string) =>
  invoke<RegionStatus>('browser_region', { action, id })

export const expandBrowser = () => invoke<void>('browser_expand')
export type BrowserProxy = { mode: 'off' | 'all' | 'auto'; address: string; domains: string }
export const browserProxy = () => invoke<BrowserProxy>('browser_proxy')
export const saveBrowserProxy = (config: BrowserProxy) => invoke<void>('save_browser_proxy', { config })
export const navigateBrowser = (op: { action: 'open'; url: string } | { action: 'back' | 'forward' | 'reload' }) =>
  invoke<void>('browser_navigate', { op })

export function layoutBrowser(rect: DOMRect | null, onAddress: (url: string) => void) {
  const status = new Channel<string>()
  status.onmessage = onAddress
  const px = (v: number) => Math.round(v * window.devicePixelRatio)
  const bounds = rect && { x: px(rect.x), y: px(rect.y), width: px(rect.width), height: px(rect.height) }
  return invoke<void>('browser_layout', { bounds, status })
}

export const resolveAgentApproval = (requestId: string, approvalId: string, approved: boolean): Promise<void> =>
  invoke('resolve_agent_approval', { requestId, approvalId, approved })

export const defaultEngine = (): Promise<string> => invoke('default_engine')
export const chooseFile = (kind: 'engine' | 'model'): Promise<string | null> => invoke('choose_file', { kind })
export const chooseDirectory = (): Promise<string | null> => invoke('choose_directory')
export const listModels = (directory: string): Promise<LocalModel[]> => invoke('list_models', { directory })
export const registerModel = (path: string, restore = true): Promise<boolean> => invoke('register_model', { path, restore })
export const setModelProjector = (path: string, projector: string): Promise<void> => invoke('set_model_projector', { path, projector })
export const runtimeLog = (): Promise<string> => invoke('runtime_log')
export const startModel = (options: StartOptions): Promise<Connection> => invoke('start_model', { options })
export const stopModel = (): Promise<void> => invoke('stop_model')
export const discoverModels = (source: string, query: string, options: NetworkOptions): Promise<[Catalog, string]> => invoke('discover_models', { source, query, options })
export const testModelRoutes = (options: NetworkOptions): Promise<string> => invoke('test_model_routes', { options })
export const downloadEngine = (backend: string, options: NetworkOptions): Promise<string> => invoke('download_engine', { backend, options })
export const previewModelRemoval = (path: string, directory: string): Promise<RemovalPreview> => invoke('preview_model_removal', { path, directory })
export const removeModel = (path: string, directory: string, expected: string): Promise<RemovalPreview> => invoke('remove_model', { path, directory, expected })
export const downloadTasks = (): Promise<[DownloadTask[], string]> => invoke('download_tasks')
export const enqueueDownload = (id: string, repo: ModelRepo, variant: number, projector: number | null, options: NetworkOptions): Promise<void> => invoke('enqueue_download', { id, repo, variant, projector, options })
export const controlDownload = (id: string, action: 'pause' | 'cancel' | 'resume' | 'remove', options: NetworkOptions): Promise<void> => invoke('control_download', { id, action, options })

export function stopChat(requestId: string): Promise<boolean> {
  return invoke('stop_chat', { requestId })
}
