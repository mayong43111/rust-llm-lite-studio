import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import Markdown from 'react-markdown'
import remarkGfm from 'remark-gfm'
import {
  ArrowUp,
  BookOpen,
  CalendarDays,
  ShieldCheck,
  Boxes,
  ChevronDown,
  Compass,
  Globe,
  History,
  ImageIcon,
  Lightbulb,
  LoaderCircle,
  MessageCircle,
  PanelLeftClose,
  PanelLeftOpen,
  Paperclip,
  PenLine,
  Plus,
  Scan,
  Settings2,
  Sparkles,
  Square,
  TerminalSquare,
  Trash2,
  X,
} from 'lucide-react'
import { ConsolePage } from './pages/ConsolePage'
import { DailyPage } from './pages/DailyPage'
import { KnowledgePage } from './pages/KnowledgePage'
import { knowledgeChat, type Evidence, type Library } from './backend'
import { BrowserPane } from './BrowserPane'
import { browserRegion, navigateBrowser, type ListContext, type RegionStatus } from './backend'
import { ModelsPage } from './pages/ModelsPage'
import { ImageModelsPage } from './pages/ImageModelsPage'
import { DismissibleAlert } from './DismissibleAlert'
import { SettingsPage } from './pages/SettingsPage'
import type { SettingsSection } from './pages/SettingsPage'
import { agentChat, captureRegion, confirmChatAction, connectLocal, currentConnection, defaultEngine, desktopAvailable, expandBrowser, listModels, projectorForModel, registerModel, resolveAgentApproval, resumeModel, startModel, stopChat, stopModel } from './backend'
import type { ChatInput, Connection, LocalModel } from './backend'
import { defaultSettings, loadSettings, modelEngine, saveEngineProfile, SETTINGS_KEY, validateSettings } from './settings'
import type { AppSettings } from './settings'
import { addImage, captureScreen, deleteImages, readImage, storeImage } from './attachments'
import { generateImage, imageIntent, imagePrompt, stopImage, type ImageMode } from './image'
import { displayPath, isStrata, samePath } from './paths'
import type { Attachment } from './attachments'
import './App.css'
import './pages.css'

type Draft = {
  id: string
  libraryId?: string
  text: string
  updatedAt: number
  messages: ChatMessage[]
  attachments: Attachment[]
}

type ChatMessage = {
  id: string
  role: 'user' | 'assistant'
  content: string
  status: 'complete' | 'streaming' | 'error' | 'stopped'
  error?: string
  imagePrompt?: string
  attachments?: Attachment[]
  steps?: AgentStep[]
  sources?: Evidence[]
  completedAt?: number
  elapsedMs?: number
  tokens?: number | null
  speed?: number | null
}

type AgentStep = { id: string; kind: 'command' | 'search' | 'browser'; details: string; status: 'pending' | 'running' | 'completed' | 'failed' | 'rejected' | 'interrupted'; result?: string; error?: string }
type Generation = { id: string; draftId: string; answerId: string; image: boolean }

type StoredDrafts = {
  drafts: Draft[]
  activeId: string
  theme: 'light' | 'dark'
}

const STORAGE_KEY = 'lite-assistant.drafts.v1'
type Page = 'chat' | 'image' | 'imageModels' | 'daily' | 'knowledge' | 'models' | 'console' | 'settings'

function createDraft(): Draft {
  return { id: crypto.randomUUID(), text: '', updatedAt: Date.now(), messages: [], attachments: [] }
}

function validAttachment(value: unknown): value is Attachment {
  return typeof value === 'object' && value !== null && 'id' in value && typeof value.id === 'string' &&
    'name' in value && typeof value.name === 'string'
}

function validMessage(message: unknown): message is ChatMessage {
  return typeof message === 'object' && message !== null &&
    'id' in message && typeof message.id === 'string' &&
    'role' in message && (message.role === 'user' || message.role === 'assistant') &&
    'content' in message && typeof message.content === 'string' &&
    'status' in message && ['complete', 'streaming', 'error', 'stopped'].includes(String(message.status)) &&
    (!('error' in message) || typeof message.error === 'string') &&
    (!('imagePrompt' in message) || typeof message.imagePrompt === 'string') &&
    (!('completedAt' in message) || typeof message.completedAt === 'number') &&
    (!('elapsedMs' in message) || typeof message.elapsedMs === 'number') &&
    (!('tokens' in message) || message.tokens === null || typeof message.tokens === 'number') &&
    (!('speed' in message) || message.speed === null || typeof message.speed === 'number') &&
    (!('attachments' in message) || (Array.isArray(message.attachments) && message.attachments.every(validAttachment))) &&
    (!('sources' in message) || (Array.isArray(message.sources) && message.sources.every((source: unknown) =>
      typeof source === 'object' && source !== null && 'file' in source && typeof source.file === 'string' &&
      'text' in source && typeof source.text === 'string' && 'part' in source && typeof source.part === 'number'))) &&
    (!('steps' in message) || (Array.isArray(message.steps) && message.steps.every((step: unknown) =>
      typeof step === 'object' && step !== null && 'id' in step && typeof step.id === 'string' &&
      'kind' in step && (step.kind === 'command' || step.kind === 'search' || step.kind === 'browser') &&
      'details' in step && typeof step.details === 'string' && 'status' in step &&
      ['pending', 'running', 'completed', 'failed', 'rejected', 'interrupted'].includes(String(step.status)) &&
      (!('result' in step) || typeof step.result === 'string') && (!('error' in step) || typeof step.error === 'string'))))
}

function draftTitle(draft: Draft): string {
  return (draft.messages.find((message) => message.role === 'user')?.content || draft.text)
    .replace(/\s+/g, ' ').trim() || '新对话'
}

function loadDrafts(): StoredDrafts {
  const saved = localStorage.getItem(STORAGE_KEY)
  if (saved) {
    const data: unknown = JSON.parse(saved)
    if (
      typeof data === 'object' && data !== null &&
      'drafts' in data && Array.isArray(data.drafts) &&
      data.drafts.every((draft: unknown) =>
        typeof draft === 'object' && draft !== null &&
        'id' in draft && typeof draft.id === 'string' &&
        (!('libraryId' in draft) || (typeof draft.libraryId === 'string' && /^[a-f0-9]{64}$/.test(draft.libraryId))) &&
        'text' in draft && typeof draft.text === 'string' &&
        'updatedAt' in draft && typeof draft.updatedAt === 'number' &&
        (!('attachments' in draft) || (Array.isArray(draft.attachments) && draft.attachments.every(validAttachment))) &&
        (!('messages' in draft) || (Array.isArray(draft.messages) && draft.messages.every(validMessage))),
      ) &&
      'activeId' in data && typeof data.activeId === 'string' &&
      data.drafts.some((draft: Draft) => draft.id === data.activeId)
    ) {
      const theme = 'theme' in data && data.theme === 'dark' ? 'dark' : 'light'
      const drafts: Draft[] = data.drafts.map((draft: Draft) => ({
        ...draft,
        attachments: draft.attachments ?? [],
        messages: (draft.messages ?? []).map((message) =>
          message.status === 'streaming' ? { ...message, status: 'stopped' as const, steps: message.steps?.map((step) => step.status === 'pending' || step.status === 'running' ? { ...step, status: 'interrupted' as const } : step) } : message,
        ),
      }))
      return { drafts, activeId: data.activeId, theme }
    }
    throw new Error('草稿数据格式不正确')
  }
  const draft = createDraft()
  return { drafts: [draft], activeId: draft.id, theme: 'light' }
}

const prompts = [
  { icon: Lightbulb, label: '解释一个概念', text: '请用通俗易懂的语言解释：' },
  { icon: PenLine, label: '帮我整理文字', text: '请帮我整理下面的文字，让表达更加清晰：\n' },
  { icon: Compass, label: '一起梳理思路', text: '请帮我梳理一下这个问题的思路：' },
  { icon: BookOpen, label: '学习新知识', text: '我想了解这个话题，请从基础开始介绍：' },
]

function App() {
  const [initial] = useState(() => {
    try {
      return { data: loadDrafts(), error: '' }
    } catch {
      const draft = createDraft()
      return { data: { drafts: [draft], activeId: draft.id, theme: 'light' as const }, error: '无法读取本地草稿，请检查本地存储。' }
    }
  })
  const [drafts, setDrafts] = useState(initial.data.drafts)
  const [activeId, setActiveId] = useState(initial.data.activeId)
  const [storageError, setStorageError] = useState(initial.error)
  const [theme, setTheme] = useState<'light' | 'dark'>(initial.data.theme)
  const [page, setPage] = useState<Page>('chat')
  const [collapsed, setSidebarCollapsed] = useState(false)
  const [browserOpen, setBrowserOpen] = useState(false)
  const [region, setRegion] = useState<(RegionStatus & { id: string }) | null>(null)
  const [regionStarting, setRegionStarting] = useState(false)
  const regionId = useRef('')
  const lastList = useRef<{ answerId: string; scope?: string; context: ListContext } | null>(null)
  const [narrow, setNarrow] = useState(window.innerWidth < 940)
  const browserVisible = browserOpen && page === 'chat'
  const sidebarCollapsed = collapsed || (browserVisible && narrow)
  useEffect(() => {
    const resize = () => setNarrow(window.innerWidth < 940)
    window.addEventListener('resize', resize)
    return () => window.removeEventListener('resize', resize)
  }, [])
  const [settingsSection, setSettingsSection] = useState<SettingsSection>('runtime')
  const [connection, setConnection] = useState<Connection | null>(null)
  const [settingsInitial] = useState(() => {
    try { return { data: loadSettings(), error: '' } }
    catch { return { data: { ...defaultSettings }, error: '无法读取设置，请检查本地存储。' } }
  })
  const [settings, setSettings] = useState<AppSettings>(settingsInitial.data)
  const [settingsError, setSettingsError] = useState(settingsInitial.error)
  const [activeSettings, setActiveSettings] = useState<AppSettings | null>(null)
  const [models, setModels] = useState<LocalModel[]>([])
  const [modelsError, setModelsError] = useState('')
  const [port, setPort] = useState('')
  const [connecting, setConnecting] = useState(false)
  const [loadingModelPath, setLoadingModelPath] = useState<string | null>(null)
  const [connectionError, setConnectionError] = useState('')
  const [chatError, setChatError] = useState('')
  const [images, setImages] = useState<Record<string, string>>({})
  const [addingImage, setAddingImage] = useState(false)
  const [generation, setGeneration] = useState<Generation | null>(null)
  const [dailyBusy, setDailyBusy] = useState(false)
  const [wikiBusy, setWikiBusy] = useState(false)
  const [libraries, setLibraries] = useState<Library[]>([])
  const taskBusy = dailyBusy || wikiBusy
  const [reportUrl, setReportUrl] = useState('')
  const [progress, setProgress] = useState('')
  const [imageMode, setImageMode] = useState<ImageMode>('自动')
  const [referenceId, setReferenceId] = useState('')
  const [useAgent, setUseAgent] = useState(true)
  const [preview, setPreview] = useState<{ key: string; text: string } | null>(null)
  const [allowAll, setAllowAll] = useState(false)
  const allowedDraft = useRef<string | null>(null)
  const [approvalBusy, setApprovalBusy] = useState<string | null>(null)
  const [stopping, setStopping] = useState(false)
  const draftsRef = useRef(drafts)
  const activeIdRef = useRef(activeId)
  const themeRef = useRef(theme)
  const generationRef = useRef<Generation | null>(null)
  const addingImageRef = useRef(false)
  const inputRef = useRef<HTMLTextAreaElement>(null)
  const modelPickerRef = useRef<HTMLDetailsElement>(null)
  const messagesRef = useRef<HTMLDivElement>(null)
  const fileRef = useRef<HTMLInputElement>(null)
  const followMessages = useRef(true)
  const legacyModelChecked = useRef(false)
  const [modelRevision, setModelRevision] = useState(0)
  const [installingEngine, setInstallingEngine] = useState(false)
  const active = drafts.find((draft) => draft.id === activeId)
  const studio = page === 'image'
  const historyImages = active?.messages.flatMap((message) => message.attachments ?? []) ?? []
  const reference = historyImages.find((item) => item.id === referenceId) ?? historyImages.at(-1)
  const intent = desktopAvailable && !active?.libraryId && !browserVisible
    ? imageIntent(imageMode, active?.text ?? '', !!active?.attachments.length, !!reference) : '聊天'
  const drawing = intent !== '聊天'
  const refs = active?.attachments.length ? active.attachments : intent === '改图' && reference ? [reference] : []
  const previewKey = JSON.stringify([activeId, active?.text, intent, refs.map((ref) => ref.id)])
  const reviewing = drawing && useAgent && preview?.key === previewKey
  const suspended = !connection && !!activeSettings
  const modelStatus = loadingModelPath ? '模型加载中' : connecting ? '处理中' : connection ? '模型已连接' : suspended ? '聊天模型已暂停' : '模型未连接'
  const canSend = !connecting && (drawing ? !!active?.text.trim() : !!connection || suspended)
  const recent = drafts.filter((draft) => draft.text.trim() || draft.messages.length || draft.attachments.length).sort((a, b) => b.updatedAt - a.updatedAt)
  const title = active ? draftTitle(active) : '新对话'
  const loadingModelName = loadingModelPath && (models.find((model) => model.path === loadingModelPath)?.name ?? loadingModelPath.split(/[/\\]/).pop() ?? loadingModelPath)
  const imageIds = JSON.stringify([...(active?.attachments ?? []), ...(active?.messages.flatMap((message) => message.attachments ?? []) ?? [])].map((item) => item.id))

  useEffect(() => {
    if (!desktopAvailable || settings.engine !== 'llama-server') return
    let active = true
    void defaultEngine(settings.backend, settings.enginePath).then((path) => {
      if (active && path && path !== settings.enginePath) setSettings((current) => ({ ...current, enginePath: path }))
    }).catch((error: unknown) => { if (active) setModelsError(String(error)) })
    return () => { active = false }
  }, [settings.engine, settings.backend, settings.enginePath])

  useEffect(() => {
    if (!desktopAvailable) return
    let active = true
    void (async () => {
      try {
        let items = await listModels(settings.modelDirectory, settings.engine)
        if (!active) return
        setModels(items)
        setModelsError('')
        if (settings.engine === 'llama-server' && !legacyModelChecked.current) {
          legacyModelChecked.current = true
          const legacy = settingsInitial.data.modelPath
          if (legacy && !isStrata(legacy) && !items.some((model) => samePath(model.path, legacy))) {
            if (await registerModel(legacy, settings.engine, false) && active) {
              items = await listModels(settings.modelDirectory, settings.engine)
              if (active) setModels(items)
            }
          }
        }
      } catch (error) { if (active) setModelsError(String(error)) }
    })()
    return () => { active = false }
  }, [settings.engine, settings.modelDirectory, settingsInitial.data.modelPath, modelRevision])

  useEffect(() => {
    let active = true
    const ids: string[] = JSON.parse(imageIds)
    void Promise.all(ids.map(async (id) => [id, await readImage(id)] as const)).then((entries) => {
      if (active) setImages(Object.fromEntries(entries))
    }).catch((error: unknown) => { if (active) setChatError(String(error)) })
    return () => { active = false }
  }, [imageIds])

  useLayoutEffect(() => {
    const input = inputRef.current
    if (!input) return
    input.style.height = 'auto'
    input.style.height = `${Math.min(input.scrollHeight, 168)}px`
  }, [activeId, active?.text])

  useLayoutEffect(() => {
    followMessages.current = true
  }, [activeId])

  useLayoutEffect(() => {
    const element = messagesRef.current
    if (element && followMessages.current) element.scrollTop = element.scrollHeight
  }, [activeId, active?.messages])

  async function confirmAction(message: string) {
    if (!browserVisible) return window.confirm(message)
    try { return await confirmChatAction(message) }
    catch (error) {
      setChatError(`无法显示确认窗口：${String(error)}`)
      return false
    }
  }

  async function setApprovalMode(allow: boolean) {
    const id = activeIdRef.current
    if (allow && !await confirmAction('允许当前会话自动运行 PowerShell 命令和浏览器操作？按回车、标准表单提交和可识别的发送、发布按钮仍需确认。其他点击和填写也可能发送数据。命令拥有当前用户权限，无沙箱，可修改或删除文件、联网发送数据。切换会话或重启后恢复手动审批。')) return
    if (allow && (id !== activeIdRef.current || generationRef.current)) return
    allowedDraft.current = allow ? activeIdRef.current : null
    setAllowAll(allow)
  }

  function saveDrafts(nextDrafts: Draft[], nextActiveId: string) {
    if (nextActiveId !== activeIdRef.current) {
      setApprovalMode(false)
      setReferenceId('')
      setPreview(null)
      setImageMode(studio ? '画图' : '自动')
    }
    draftsRef.current = nextDrafts
    activeIdRef.current = nextActiveId
    setDrafts(nextDrafts)
    setActiveId(nextActiveId)
    if (initial.error) return
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify({ drafts: nextDrafts, activeId: nextActiveId, theme: themeRef.current }))
      setStorageError('')
    } catch {
      setStorageError('无法保存草稿，请检查本地存储。')
    }
  }

  function changeTheme(nextTheme: 'light' | 'dark') {
    themeRef.current = nextTheme
    setTheme(nextTheme)
    saveDrafts(draftsRef.current, activeIdRef.current)
  }

  function saveSettings(next: AppSettings): boolean {
    if (settingsInitial.error) return false
    if (next.engine !== settings.engine && (connection || suspended || connecting || installingEngine || taskBusy || generationRef.current)) {
      setSettingsError('切换引擎前请先停止模型并结束当前任务。')
      return false
    }
    try {
      if (next.engine !== settings.engine) saveEngineProfile(settings)
      localStorage.setItem(SETTINGS_KEY, JSON.stringify(next))
      if (next.engine !== settings.engine) {
        setModels([])
        setModelsError('')
        setConnectionError('')
      }
      setSettings(next)
      setSettingsError('')
      return true
    } catch {
      setSettingsError('无法保存设置，请检查本地存储。')
      return false
    }
  }

  function refreshModels() {
    setModelRevision((revision) => revision + 1)
  }

  function openEngineSettings() {
    setSettingsSection('inference')
    setPage('settings')
  }

  async function start(path = settings.modelPath, current = settings) {
    if (generationRef.current || connecting) return
    const next = { ...current, modelPath: path }
    const invalid = validateSettings(next)
    if (invalid) { setConnectionError(invalid); return }
    if (path && modelEngine(path) !== next.engine) {
      setConnectionError(`请先在「引擎启动参数」中选择 ${modelEngine(path)} 并保存。`)
      return
    }
    if (!next.modelPath || (next.engine === 'llama-server' && !next.enginePath)) { setConnectionError('请选择本机 llama-server 和模型文件。'); return }
    setConnecting(true)
    setLoadingModelPath(next.modelPath)
    setConnectionError('')
    setConnection(null)
    setActiveSettings(null)
    try {
      const current = await startModel({
        engine: next.engine, enginePath: next.enginePath, modelPath: next.modelPath, projectorPath: next.projectorPath,
        backend: next.backend, context: Number(next.context), threads: Number(next.threads), layers: Number(next.layers),
      })
      setConnection(current)
      setActiveSettings(next)
      saveSettings(next)
      if (next.engine === 'Strata' && next.projectorPath && !current.vision) {
        setConnectionError('模型已连接，但 Strata 未启用图片支持。请检查视觉组件和运行控制台。')
      }
    } catch (error) {
      try {
        const current = await currentConnection()
        setConnection(current)
        if (suspended || (current && current.port === connection?.port)) setActiveSettings(activeSettings)
        setConnectionError(String(error))
      } catch (statusError) { setConnectionError(`${String(error)}；无法读取连接状态：${String(statusError)}`) }
    }
    finally { setLoadingModelPath(null); setConnecting(false) }
  }

  async function stopRuntime() {
    if (generationRef.current || connecting) return
    setConnecting(true)
    try {
      await stopModel()
      setConnection(null)
      setActiveSettings(null)
      setConnectionError('')
    } catch (error) { setConnectionError(String(error)) }
    finally { setConnecting(false) }
  }

  async function preloadChat() {
    if (!suspended || connecting || generationRef.current || taskBusy) return
    setConnecting(true)
    setConnectionError('')
    setLoadingModelPath(activeSettings.modelPath)
    try {
      const current = await resumeModel()
      setConnection(current)
      if (activeSettings.projectorPath && !current.vision) setConnectionError('聊天模型已恢复，但未启用图片支持。')
      return current
    } catch (error) {
      setConnectionError(`恢复聊天模型失败：${String(error)}`)
    } finally {
      setLoadingModelPath(null)
      setConnecting(false)
    }
  }

  function updateText(text: string) {
    saveDrafts(draftsRef.current.map((draft) =>
      draft.id === activeIdRef.current ? { ...draft, text, updatedAt: Date.now() } : draft,
    ), activeIdRef.current)
  }

  function updateDraft(id: string, update: (draft: Draft) => Draft) {
    saveDrafts(draftsRef.current.map((draft) => draft.id === id ? update(draft) : draft), activeIdRef.current)
  }

  async function connect() {
    if (!desktopAvailable) {
      setConnectionError('请在桌面程序中连接本地模型服务。')
      return
    }
    const value = Number(port)
    if (!Number.isInteger(value) || value < 1 || value > 65535) {
      setConnectionError('请输入 1 到 65535 之间的服务端口。')
      return
    }
    setConnecting(true)
    setConnectionError('')
    try {
      setConnection(await connectLocal(value))
      setActiveSettings(null)
    } catch (error) {
      setConnectionError(String(error))
    } finally {
      setConnecting(false)
    }
  }

  const changeRegion = useCallback(async (action: Parameters<typeof browserRegion>[0], previous?: RegionStatus['state']) => {
    const id = action === 'start' ? crypto.randomUUID() : regionId.current
    if (!id) return
    if (action === 'start') {
      regionId.current = id
      setRegionStarting(true)
      setChatError('')
    }
    try {
      const result = await browserRegion(action, id)
      if (regionId.current !== id) return
      if (result.state === 'idle') {
        regionId.current = ''
        setRegion(null)
        if (previous === 'selected' && !generationRef.current) setChatError('网页选区已取消或失效。')
      } else if (previous === result.state) {
        return
      } else {
        setRegion({ id, ...result })
        if (result.state === 'selected' && action === 'status') inputRef.current?.focus()
      }
    } catch (error) {
      if (regionId.current !== id) return
      regionId.current = ''
      setRegion(null)
      setChatError(String(error))
    } finally {
      if (action === 'start' && (regionId.current === id || !regionId.current)) setRegionStarting(false)
    }
  }, [setChatError])

  useEffect(() => {
    if (!region) return
    let polling = false
    const timer = window.setInterval(async () => {
      if (polling || regionId.current !== region.id) return
      polling = true
      await changeRegion('status', region.state)
      polling = false
    }, region.state === 'picking' ? 180 : 1000)
    function escape(event: KeyboardEvent) {
      if (event.key === 'Escape' && !generationRef.current) void changeRegion('clear')
    }
    window.addEventListener('keydown', escape)
    return () => {
      window.clearInterval(timer)
      window.removeEventListener('keydown', escape)
    }
  }, [region, changeRegion])

  useEffect(() => {
    if (regionId.current && browserVisible) void changeRegion('clear')
    else {
      regionId.current = ''
      setRegion(null)
      setRegionStarting(false)
    }
  }, [browserVisible, activeId, changeRegion])

  const browserTabChanged = useCallback(() => {
    regionId.current = ''
    setRegion(null)
    setRegionStarting(false)
    lastList.current = null
  }, [])

  async function submit(approvedPrompt?: string) {
    if (taskBusy) { setChatError(wikiBusy ? '正在整理 Wiki，请等待完成或停止整理。' : '日报正在生成，请先等待完成或停止日报。'); return }
    const draft = draftsRef.current.find((item) => item.id === activeIdRef.current)
    if (!draft || !canSend || generationRef.current || addingImage || regionStarting || region?.state === 'picking' || (!draft.text.trim() && !draft.attachments.length)) return
    if (draft.libraryId && !libraries.some((item) => item.id === draft.libraryId)) { setChatError('此会话的知识库不可用，请检查资料或新建对话。'); return }
    const scope = browserVisible && !draft.libraryId ? region?.id : undefined
    if (intent === '改图' && !draft.attachments.length && !reference) { setChatError('请添加参考图，或在有图片的对话中改图。'); return }
    const planning = drawing && useAgent && approvedPrompt === undefined
    let service = connection
    if (suspended && (planning || !drawing)) {
      service = await preloadChat() ?? null
      if (!service || activeIdRef.current !== draft.id || draftsRef.current.find((item) => item.id === draft.id) !== draft) return
    }
    if (!drawing && draft.attachments.length && !service?.vision) { setChatError('当前模型不支持图片，请启用匹配的视觉组件。'); return }
    if (planning && !service) {
      if (window.confirm('Agent 需要连接聊天模型。确定前往模型管理，取消则直接使用原文绘图。')) {
        setPage('models')
        return
      }
      return submit(draft.text.trim())
    }
    if (approvedPrompt !== undefined && !approvedPrompt.trim()) { setChatError('绘图提示词不能为空。'); return }
    const input: { role: 'user' | 'assistant'; content: string; attachments?: Attachment[] }[] = []
    for (let i = 0; !scope && i + 1 < draft.messages.length; i += 2) {
      const question = draft.messages[i]
      const answer = draft.messages[i + 1]
      if (question.role === 'user' && answer.role === 'assistant' && answer.status === 'complete' && !answer.attachments?.length) {
        input.push({ role: 'user', content: question.content, attachments: question.attachments }, { role: 'assistant', content: answer.content })
      }
    }
    const question: ChatMessage = { id: crypto.randomUUID(), role: 'user', content: draft.text.trim() || '请描述这张图片。', status: 'complete', attachments: draft.attachments }
    const answer: ChatMessage = { id: crypto.randomUUID(), role: 'assistant', content: '', status: 'streaming' }
    const request = { id: crypto.randomUUID(), draftId: draft.id, answerId: answer.id, image: drawing && !planning }
    setChatError('')
    generationRef.current = request
    setGeneration(request)
    followMessages.current = true
    let inserted = false
    const updateAnswer = (change: (message: ChatMessage) => ChatMessage) => updateDraft(draft.id, (item) => ({
      ...item,
      messages: item.messages.map((message) => message.id === answer.id ? change(message) : message),
    }))
    try {
      if (drawing) {
        const inputs = await Promise.all(refs.map((item) => readImage(item.id)))
        if (planning) {
          setProgress('Agent 正在编写绘图提示词…')
          const text = await imagePrompt(request.id, question.content, inputs)
          if (text && activeIdRef.current === draft.id) setPreview({ key: previewKey, text })
          return
        }
        const prompt = approvedPrompt?.trim() ?? question.content
        answer.imagePrompt = prompt
        setPreview(null)
        updateDraft(draft.id, (item) => ({ ...item, text: '', attachments: [], updatedAt: Date.now(), messages: [...item.messages, question, answer] }))
        inserted = true
        setProgress('正在检查绘图组件与可用显存…')
        const result = await generateImage({
          requestId: request.id, prompt, images: inputs, directory: settings.imageDirectory,
          components: { model: settings.imageModel, encoder: settings.imageEncoder, vae: settings.imageVae, lora: settings.imageLora },
          size: Number(settings.imageSize), steps: Number(settings.imageSteps),
        }, (message) => { if (generationRef.current === request) setProgress(message) })
        if (!result.image) {
          updateAnswer((message) => ({ ...message, status: 'stopped' }))
          return
        }
        const output = await storeImage(result.image, `Qwen-Image-${Date.now()}.png`)
        updateAnswer((message) => ({ ...message, status: 'complete', content: `${inputs.length ? '图片已编辑' : '图片已生成'} · ${result.timing}`, attachments: [output] }))
        if (activeIdRef.current === draft.id) setReferenceId('')
        return
      }
      if (!service) throw new Error('模型未连接。')
      const context = [...input.slice(draft.libraryId ? -2 : -100), { role: 'user' as const, content: question.content, attachments: question.attachments }]
      let remaining = 3
      const payload: ChatInput[] = []
      for (const item of context.slice().reverse()) {
        const selected = service.vision && remaining > 0 ? (item.attachments ?? []).slice(-remaining) : []
        remaining -= selected.length
        payload.unshift({ role: item.role, content: item.content, ...(selected.length ? { images: await Promise.all(selected.map((attachment) => readImage(attachment.id))) } : {}) })
      }
      updateDraft(draft.id, (item) => ({ ...item, text: '', attachments: [], updatedAt: Date.now(), messages: [...item.messages, question, answer] }))
      inserted = true
      const options = {
        temperature: Number(settings.temperature), topP: Number(settings.topP), maxTokens: Number(settings.maxTokens),
      }
      const started = performance.now()
      const previous = lastList.current
      const listContext = browserVisible && previous && previous.answerId === draft.messages.at(-1)?.id && previous.scope === scope ? previous.context : undefined
      const outcome = draft.libraryId ? await knowledgeChat(draft.libraryId, request.id, payload, options, (event) => {
        if (event.type === 'sources') updateAnswer((message) => ({ ...message, sources: event.sources }))
        else if (event.type === 'delta') updateAnswer((message) => ({ ...message, content: message.content + event.text }))
      }) : await agentChat(request.id, payload, options, browserVisible, scope, listContext, Number(settings.browserReadChars), (event) => {
        if (event.type === 'progress') setProgress(event.text)
        else if (event.type === 'listContext') lastList.current = { answerId: answer.id, scope, context: event.context }
        else if (event.type === 'delta') updateAnswer((message) => ({ ...message, content: message.content + event.text }))
        else if (event.type === 'usage') updateAnswer((message) => ({ ...message, tokens: event.tokens, speed: event.speed }))
        else if (event.type === 'approval') {
          setProgress('')
          if (generationRef.current?.id !== request.id) return
          const step: AgentStep = { id: event.id, kind: event.kind, details: event.details, status: 'pending' }
          updateAnswer((message) => ({ ...message, steps: [...(message.steps ?? []), step] }))
          if (allowedDraft.current === draft.id && event.confirm === false) void decideApproval(step, true)
        } else updateAnswer((message) => ({ ...message, steps: (message.steps ?? []).map((step) => step.id === event.id ? { ...step, status: event.approved ? event.success ? 'completed' : 'failed' : 'rejected', result: event.result } : step) }))
      })
      const elapsedMs = performance.now() - started
      const completedAt = Date.now()
      updateAnswer((message) => outcome === 'completed' ? { ...message, status: 'complete', completedAt, elapsedMs } : { ...message, status: 'stopped' })
    } catch (error) {
      if (inserted) updateAnswer((message) => ({ ...message, status: 'error', error: String(error) }))
      else setChatError(String(error))
    } finally {
      if (request.image) {
        try {
          const current = await currentConnection()
          setConnection(current)
        } catch (error) { setConnectionError(`无法确认聊天模型状态：${String(error)}`) }
      }
      if (inserted) updateAnswer((message) => ({ ...message, steps: message.steps?.map((step) => step.status === 'pending' || step.status === 'running' ? { ...step, status: 'interrupted' } : step) }))
      generationRef.current = null
      setGeneration(null)
      setProgress('')
      setStopping(false)
      setApprovalBusy(null)
    }
  }

  async function decideApproval(step: AgentStep, approved: boolean) {
    const request = generationRef.current
    if (!request || approvalBusy || step.status !== 'pending') return
    setApprovalBusy(step.id)
    const updateStep = (change: (item: AgentStep) => AgentStep) => updateDraft(request.draftId, (draft) => ({
      ...draft, messages: draft.messages.map((message) => message.id === request.answerId ? {
        ...message, steps: message.steps?.map((item) => item.id === step.id ? change(item) : item),
      } : message),
    }))
    try {
      await resolveAgentApproval(request.id, step.id, approved)
      updateStep((item) => item.status === 'pending' ? { ...item, status: approved ? 'running' : 'rejected', error: undefined } : item)
    } catch (error) {
      updateStep((item) => ({ ...item, error: String(error) }))
    } finally { setApprovalBusy(null) }
  }

  async function attach(source: File[] | 'screenshot') {
    const draftId = activeIdRef.current
    const draft = draftsRef.current.find((item) => item.id === draftId)
    if (!draft || addingImageRef.current) return
    if (draft.attachments.length + (source === 'screenshot' ? 1 : source.length) > 3) { setChatError('每条消息最多添加 3 张图片。'); return }
    addingImageRef.current = true
    setAddingImage(true)
    setChatError('')
    const added: Attachment[] = []
    try {
      if (source === 'screenshot') {
        const blob = await (desktopAvailable ? captureRegion() : captureScreen())
        if (!blob) return
        added.push(await addImage(blob, '截图'))
      } else {
        for (const file of source) added.push(await addImage(file, file.name))
      }
      if (!draftsRef.current.some((item) => item.id === draftId)) {
        await deleteImages(added.map((item) => item.id))
        return
      }
      updateDraft(draftId, (item) => ({ ...item, attachments: [...item.attachments, ...added], updatedAt: Date.now() }))
    } catch (error) {
      try { await deleteImages(added.map((item) => item.id)) }
      catch (cleanup) { setChatError(`添加附件失败：${String(error)}；清理失败：${String(cleanup)}`); return }
      setChatError(source === 'screenshot' ? `截图失败：${String(error)}` : String(error))
    } finally { addingImageRef.current = false; setAddingImage(false) }
  }

  async function removeAttachment(id: string) {
    const draft = draftsRef.current.find((item) => item.id === activeIdRef.current)
    if (!draft) return
    try {
      await deleteImages([id])
      updateDraft(draft.id, (item) => ({ ...item, attachments: item.attachments.filter((entry) => entry.id !== id) }))
    } catch (error) { setChatError(String(error)) }
  }

  async function stop() {
    const request = generationRef.current
    if (!request || stopping) return
    setStopping(true)
    try {
      if (!await (request.image ? stopImage : stopChat)(request.id)) {
        if (generationRef.current?.id === request.id) setChatError('未能停止回复，请重试。')
        setStopping(false)
      }
    } catch (error) {
      setChatError(`停止生成失败：${String(error)}`)
      setStopping(false)
    }
  }

  function insertPrompt(text: string) {
    const input = inputRef.current
    if (!input) return
    input.setRangeText(text, input.selectionStart, input.selectionEnd, 'end')
    updateText(input.value)
    input.focus()
  }

  function newChat(libraryId?: string, preload = true) {
    if (preload) void preloadChat()
    setPage('chat')
    if (libraryId) setBrowserOpen(false)
    setChatError('')
    const existing = draftsRef.current.find((draft) => draft.libraryId === libraryId && !draft.text.trim() && !draft.messages.length && !draft.attachments.length)
    if (existing) {
      saveDrafts(draftsRef.current, existing.id)
    } else {
      const draft = { ...createDraft(), libraryId }
      saveDrafts([draft, ...draftsRef.current], draft.id)
    }
    setImageMode('自动')
    requestAnimationFrame(() => inputRef.current?.focus())
  }

  function openStudio(id = '') {
    if (active?.libraryId) newChat(undefined, false)
    setBrowserOpen(false)
    setPage('image')
    setReferenceId(id)
    setImageMode(id || active?.attachments.length ? '改图' : '画图')
    requestAnimationFrame(() => inputRef.current?.focus())
  }

  async function deleteDraft(id: string, clearCurrent = false) {
    if (!await confirmAction(clearCurrent ? '清空当前会话的消息、草稿和附件？此操作无法撤销，其他会话不受影响。' : '删除这条对话？')) return
    if (generationRef.current?.draftId === id) return
    if (clearCurrent && (id !== activeIdRef.current || addingImageRef.current)) return
    const remaining = draftsRef.current.filter((draft) => draft.id !== id)
    const removed = draftsRef.current.find((draft) => draft.id === id)
    if (clearCurrent || remaining.length === 0) {
      const draft = { ...createDraft(), libraryId: clearCurrent ? removed?.libraryId : undefined }
      saveDrafts([draft, ...remaining], draft.id)
      setChatError('')
      inputRef.current?.focus()
    } else {
      saveDrafts(remaining, id === activeIdRef.current ? remaining[0].id : activeIdRef.current)
    }
    if (removed) void deleteImages([...removed.attachments, ...removed.messages.flatMap((message) => message.attachments ?? [])].map((item) => item.id)).catch((error: unknown) => setChatError(`清理附件失败：${String(error)}`))
  }

  return (
    <div className="app-shell" data-theme={theme}>
      <aside className={`sidebar ${sidebarCollapsed ? 'collapsed' : ''}`} aria-label="侧边栏">
        <div className="brand">
          {!sidebarCollapsed && <><div className="brand-mark"><Sparkles size={19} strokeWidth={2} /></div><div className="brand-text"><strong>Lite 助手</strong></div></>}
          <button className="sidebar-toggle icon-button" aria-label={sidebarCollapsed ? '展开侧边栏' : '折叠侧边栏'} title={sidebarCollapsed ? '展开侧边栏' : '折叠侧边栏'} aria-expanded={!sidebarCollapsed} aria-controls="sidebar-navigation" onClick={() => { if (browserVisible && narrow) setBrowserOpen(false); setSidebarCollapsed(!sidebarCollapsed) }}>
            {sidebarCollapsed ? <PanelLeftOpen size={18} /> : <PanelLeftClose size={18} />}
          </button>
        </div>

        <button className="new-chat" aria-label="新建对话" title={sidebarCollapsed ? '新建对话' : undefined} onClick={() => newChat()}>
          <Plus size={18} /><span>新建对话</span>
        </button>

        <nav className="main-nav" id="sidebar-navigation" aria-label="工作空间">
          <div className="nav-group" role="group" aria-labelledby="workspace-heading">
            <div className="nav-heading" id="workspace-heading">工作空间</div>
            <button className={`nav-item ${page === 'chat' && !browserOpen ? 'active' : ''}`} aria-label="对话" title={sidebarCollapsed ? '对话' : undefined} aria-current={page === 'chat' && !browserOpen ? 'page' : undefined} onClick={() => { setBrowserOpen(false); setPage('chat'); setImageMode('自动'); setReferenceId(''); void preloadChat() }}>
              <MessageCircle size={18} /><span>对话</span>
            </button>
            {desktopAvailable && <button className={`nav-item ${studio ? 'active' : ''}`} aria-label="画图" title="画图" aria-current={studio ? 'page' : undefined} onClick={() => openStudio()}>
              <ImageIcon size={18} /><span>{generation?.image ? '画图 · 生成中' : '画图'}</span>
            </button>}
            {desktopAvailable && <button className={`nav-item ${browserVisible ? 'active' : ''}`} aria-label="浏览器" title={sidebarCollapsed ? '浏览器' : undefined} aria-current={browserVisible ? 'page' : undefined} onClick={() => {
              if (browserVisible) return
              setPage('chat')
              if (active?.libraryId) newChat()
              setBrowserOpen(true)
              void expandBrowser().catch((e) => setChatError(`无法调整浏览器窗口宽度：${String(e)}`))
            }}>
              <Globe size={18} /><span>浏览器</span>
            </button>}
            {desktopAvailable && <button className={`nav-item ${page === 'daily' ? 'active' : ''}`} aria-label="日报" title={sidebarCollapsed ? '日报' : undefined} aria-current={page === 'daily' ? 'page' : undefined} onClick={() => setPage('daily')}>
              <CalendarDays size={18} /><span>{dailyBusy ? '日报 · 生成中' : '日报'}</span>
            </button>}
            {desktopAvailable && <button className={`nav-item ${page === 'knowledge' ? 'active' : ''}`} aria-label="知识库" title={sidebarCollapsed ? '知识库' : undefined} aria-current={page === 'knowledge' ? 'page' : undefined} onClick={() => setPage('knowledge')}>
              <BookOpen size={18} /><span>{wikiBusy ? '知识库 · 整理中' : '知识库'}</span>
            </button>}
          </div>
          <div className="nav-group" role="group" aria-labelledby="management-heading">
            <div className="nav-heading" id="management-heading">管理</div>
            {([
              { id: 'models', label: '模型管理', icon: Boxes },
              { id: 'imageModels', label: '绘图模型', icon: ImageIcon },
              { id: 'settings', label: '设置', icon: Settings2 },
              { id: 'console', label: '运行控制台', icon: TerminalSquare },
            ] as const).map(({ id, label, icon: Icon }) => (
              <button key={id} className={`nav-item ${page === id ? 'active' : ''}`} aria-label={label} title={sidebarCollapsed ? label : undefined} aria-current={page === id ? 'page' : undefined} onClick={() => setPage(id)}>
                <Icon size={18} /><span>{label}</span>
              </button>
            ))}
          </div>
        </nav>

        {sidebarCollapsed
          ? <button className="history-expand icon-button" aria-label="展开最近对话" title="展开最近对话" onClick={() => { if (browserVisible && narrow) setBrowserOpen(false); setSidebarCollapsed(false) }}><History size={18} /></button>
          : <div className="history-heading"><span>最近对话</span></div>}
        <div className="history-list" hidden={sidebarCollapsed}>
          {recent.map((draft) => (
            <div className={`history-item ${draft.id === activeId ? 'selected' : ''}`} key={draft.id}>
              <button
                className="history-select"
                aria-current={draft.id === activeId ? 'true' : undefined}
                title={draftTitle(draft)}
                onClick={() => { if (draft.libraryId) setBrowserOpen(false); saveDrafts(drafts, draft.id); setPage('chat'); setImageMode('自动'); setReferenceId(''); void preloadChat() }}
              >
                {draft.libraryId ? <BookOpen size={15} /> : <MessageCircle size={15} />}
                <span>{draftTitle(draft)}</span>
              </button>
              <button className="history-delete icon-button" disabled={generation?.draftId === draft.id} aria-label={`删除对话：${draftTitle(draft).slice(0, 30)}`} onClick={() => deleteDraft(draft.id)}>
                <Trash2 size={15} />
              </button>
            </div>
          ))}
        </div>

        <div className="sidebar-bottom">
          {sidebarCollapsed
            ? <button className={`collapsed-status ${connection ? 'connected' : ''}`} onClick={() => setPage('models')} aria-label={`${modelStatus}，打开模型管理`} title={modelStatus}><span className="status-dot" /></button>
            : <div className={`local-status ${connection ? 'connected' : ''}`}><span className="status-dot" />{modelStatus}<button onClick={() => setPage('models')}>{connection || suspended ? '管理' : '连接'}</button></div>}
        </div>
      </aside>

      {desktopAvailable && <BrowserPane visible={browserVisible} collapsed={sidebarCollapsed} close={() => setBrowserOpen(false)}
        region={region} changeRegion={changeRegion} regionStarting={regionStarting} onTabChanged={browserTabChanged} busy={!!generation} reportUrl={reportUrl} clearReportUrl={setReportUrl} />}
      <main className="main-panel" hidden={page !== 'chat' && !studio}>
        <header className="topbar">
          <div className="topbar-content content-frame">
            <div className="page-title" title={title}>{studio ? <ImageIcon size={16} /> : <MessageCircle size={16} />}<span>{studio ? '画图 · Qwen Image 2.1' : title}</span></div>
            <button className="text-button clear-chat" disabled={!active || (!active.messages.length && !active.text && !active.attachments.length) || generation?.draftId === activeId || addingImage} onClick={() => deleteDraft(activeId, true)}>
              <Trash2 size={14} />清空会话
            </button>
            {studio ? <button className="text-button" onClick={() => setPage('imageModels')}>{settings.imageSize} × {settings.imageSize} · {settings.imageSteps} 步 · 绘图模型</button> : <div className={`engine-status ${connection ? 'connected' : ''}`}><span className="engine-dot" />{modelStatus}</div>}
          </div>
        </header>

        <div className="conversation page-scroll">
          {!active?.messages.length ? <div className="welcome-scroll content-frame">
            <div className="welcome">
              <div className="welcome-icon"><Sparkles size={25} strokeWidth={1.7} /></div>
              <h1>{studio ? '想画一张什么图？' : '今天想聊点什么？'}</h1>
              <p>{studio ? '交给 Agent 编写提示词，或直接绘图。添加图片即可编辑。' : '从一个问题开始，慢慢找到答案。'}</p>
              {!studio && <div className="suggestions">
                {prompts.map(({ icon: Icon, label, text }) => (
                  <button key={label} className="suggestion" onClick={() => insertPrompt(text)}>
                    <Icon size={18} strokeWidth={1.7} />
                    <span>{label}</span>
                    <span className="suggestion-arrow" aria-hidden="true">↗</span>
                  </button>
                ))}
              </div>}
            </div>
          </div> : <div
            className="messages-scroll"
            ref={messagesRef}
            onScroll={(event) => {
              const element = event.currentTarget
              followMessages.current = element.scrollHeight - element.scrollTop - element.clientHeight < 48
            }}
          >
            <div className="content-frame message-list" aria-live="polite">
              {active.messages.map((message) => <article key={message.id} className={`chat-message ${message.role}`}>
                <div className="message-author">{message.role === 'user' ? '你' : 'Lite 助手'}</div>
                {!!message.attachments?.length && <div className="message-images">{message.attachments.map((item) => images[item.id] && <div key={item.id}>
                  <img src={images[item.id]} alt={item.name} />
                  {desktopAvailable && !active.libraryId && <div>
                    <button className="text-button" disabled={!!generation || !!active.attachments.length} onClick={() => openStudio(item.id)}>编辑此图</button>
                    {message.role === 'assistant' && <a className="text-button" href={images[item.id]} download={item.name}>保存 PNG</a>}
                  </div>}
                </div>)}</div>}
                <div className="message-content">{message.role === 'assistant' && message.content
                  ? <Markdown remarkPlugins={[remarkGfm]} components={{
                    table: ({ children, ...props }) => <div className="markdown-table"><table {...props}>{children}</table></div>,
                    img: ({ alt }) => <span>{alt ? `[图片：${alt}]` : '[图片]'}</span>,
                    a: ({ href, children }) => <a href={href} onClick={(e) => {
                      if (!browserVisible || !href || !/^https?:\/\//i.test(href)) return
                      e.preventDefault()
                      void navigateBrowser({ action: 'open', url: href }).catch((error) => setChatError(String(error)))
                    }}>{children}</a>,
                  }}>{message.content}</Markdown>
                  : message.content || (message.status === 'streaming' ? '正在等待回复…' : '')}</div>
                {message.imagePrompt && <details className="knowledge-sources"><summary>实际绘图提示词</summary><p>{message.imagePrompt}</p></details>}
                {message.sources?.map((source, i) => <details className="knowledge-sources" key={i}>
                  <summary>[{i + 1}] {source.file} · 第 {source.part} 段</summary><p>{source.text}</p>
                </details>)}
                {!!message.steps?.length && <div className="agent-steps">{message.steps.map((step) => <section className="agent-step" key={step.id}>
                  <strong>{({ command: '命令执行', search: '网页搜索', browser: '浏览器' })[step.kind]} · {({ pending: '等待审批', running: '执行中', completed: '已完成', failed: '执行失败', rejected: '已拒绝', interrupted: '已中断' } as const)[step.status]}</strong>
                  <pre>{step.details}</pre>
                  {step.result && <details><summary>查看工具结果</summary><pre>{step.result}</pre></details>}
                  {step.error && <p className="message-error" role="alert">{step.error}</p>}
                  {step.status === 'pending' && <div className="agent-actions"><button className="secondary-button" disabled={!!approvalBusy} onClick={() => void decideApproval(step, false)}>拒绝</button><button className="primary-button" disabled={!!approvalBusy} onClick={() => void decideApproval(step, true)}>允许一次</button></div>}
                </section>)}</div>}
                {message.status === 'stopped' && <div className="message-notice">已停止</div>}
                {message.completedAt !== undefined && message.elapsedMs !== undefined && <div className="message-notice reply-stats">
                  <time title={new Date(message.completedAt).toLocaleString()}>{new Date(message.completedAt).toLocaleTimeString('zh-CN', { hour12: false })}</time>
                  <span>耗时 {(message.elapsedMs / 1000).toFixed(1)} 秒</span>
                  <span>输出 {message.tokens ?? '—'} tokens</span>
                  <span>{message.speed?.toFixed(1) ?? '—'} token/s</span>
                </div>}
                {message.status === 'error' && <div className="message-error" role="alert">{message.error}</div>}
              </article>)}
            </div>
          </div>}

          <div className="composer-wrap content-frame">
            <DismissibleAlert message={storageError} onDismiss={() => setStorageError('')} />
            <DismissibleAlert message={settingsError} onDismiss={() => setSettingsError('')} />
            <DismissibleAlert message={chatError} onDismiss={() => setChatError('')} />
            <DismissibleAlert message={connectionError} onDismiss={() => setConnectionError('')} />
            {suspended && !connecting && <div className="generation-notice">
              聊天模型已暂停，直接绘图无需恢复。
              <button className="text-button" disabled={!!generation || taskBusy} onClick={() => void preloadChat()}>后台预加载</button>
              <button className="text-button" disabled={!!generation || taskBusy} onClick={() => void stopRuntime()}>停止并释放</button>
            </div>}
            {loadingModelPath && <div className="runtime-loading" role="status"><LoaderCircle className="loading-icon" size={15} /><span title={loadingModelPath}>正在加载模型：{loadingModelName}，请稍候…</span></div>}
            {generation && generation.draftId !== activeId && <div className="generation-notice">其他对话正在生成回复</div>}
            {generation?.draftId === activeId && progress && <div className="generation-notice" role="status">{progress}</div>}
            <div className="composer">
              {desktopAvailable && !active?.libraryId && !browserVisible && <div className="image-modes">
                {(studio ? ['画图', '改图'] as const : ['自动', '聊天', '画图', '改图'] as const).map((mode) =>
                  <button key={mode} className="text-button" aria-pressed={imageMode === mode} disabled={!!generation} onClick={() => { setImageMode(mode); setReferenceId(''); if (mode === '聊天') void preloadChat() }}>{mode}</button>)}
                {drawing && <>
                  <span>{active?.attachments.length ? '使用附件改图' : intent === '改图' ? reference ? `参考：${reference.name}` : '请添加参考图' : 'Qwen Image 2.1'}</span>
                  <span className="composer-divider" aria-hidden="true" />
                  <button className="text-button" disabled={!!generation} aria-pressed={useAgent} onClick={() => setUseAgent(true)}>Agent 写提示词</button>
                  <button className="text-button" disabled={!!generation} aria-pressed={!useAgent} onClick={() => { setUseAgent(false); setPreview(null) }}>直接绘图</button>
                  <span>{useAgent ? refs.length && connection && !connection.vision ? 'Agent 仅依据文字撰写，原图仍用于编辑' : '确认提示词后才开始绘图' : '直接使用输入的描述'}</span>
                </>}
              </div>}
              {reviewing && preview && <div className="prompt-review">
                <label>确认或修改绘图提示词<textarea aria-label="绘图提示词" rows={4} value={preview.text} disabled={!!generation} onChange={(e) => setPreview({ key: previewKey, text: e.target.value })} /></label>
                <div className="action-group">
                  <button className="primary-button" disabled={!preview.text.trim() || !!generation || addingImage} onClick={() => void submit(preview.text)}>确认并绘图</button>
                  <button className="secondary-button" disabled={!!generation} onClick={() => void submit()}>重新撰写</button>
                  <button className="text-button" disabled={!!generation} onClick={() => setPreview(null)}>取消</button>
                </div>
              </div>}
              {!!active?.attachments.length && <div className="composer-attachments">{active.attachments.map((item) => <div className="attachment-preview" key={item.id}>
                {images[item.id] && <img src={images[item.id]} alt={item.name} />}
                <button aria-label={`移除${item.name}`} onClick={() => void removeAttachment(item.id)}><X size={12} /></button>
              </div>)}</div>}
              <textarea
                ref={inputRef}
                value={active?.text ?? ''}
                onChange={(event) => updateText(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === 'Enter' && !event.shiftKey && !event.nativeEvent.isComposing && canSend && !reviewing && !generationRef.current) {
                    event.preventDefault()
                    void submit()
                  }
                }}
                placeholder={drawing ? '描述画面或修改要求…' : region?.state === 'selected' ? '针对选中区域提问…' : '输入你的问题...'}
                aria-label="输入你的问题"
                rows={2}
              />
              <div className="composer-footer">
                <div className="composer-tools">
                  {!studio && <details
                    className="model-picker"
                    ref={modelPickerRef}
                    onBlur={(event) => {
                      if (!event.currentTarget.contains(event.relatedTarget)) event.currentTarget.open = false
                    }}
                    onKeyDown={(event) => {
                      if (event.key === 'Escape' && event.currentTarget.open) {
                        event.currentTarget.open = false
                        event.currentTarget.querySelector('summary')?.focus()
                      }
                    }}
                  >
                    <summary title={loadingModelPath ?? connection?.model}><Boxes size={15} /><span>{loadingModelPath ? '模型加载中…' : connection?.model ?? '选择模型'}</span><ChevronDown size={14} /></summary>
                    <div className="model-menu">
                      <div className="model-menu-title">本地模型 · {settings.engine}</div>
                      {!models.length && <div className="model-menu-empty">{desktopAvailable ? '尚未发现本地模型' : '请在桌面程序中使用本地模型'}</div>}
                      {models.map((model) => <button key={model.path} disabled={connecting || !!generation || taskBusy} title={displayPath(model.path)} onClick={async () => {
                        if (connection && !await confirmAction('启动所选模型？本应用启动的模型将被停止；外部服务不会被停止。')) return
                        if (modelPickerRef.current) modelPickerRef.current.open = false
                        void start(model.path, { ...settings, projectorPath: projectorForModel(model, settings) })
                      }}>{model.name}</button>)}
                      <button onClick={() => { if (modelPickerRef.current) modelPickerRef.current.open = false; setPage('models') }}>管理模型与下载 <span>→</span></button>
                    </div>
                  </details>}
                  {desktopAvailable && !browserVisible && !studio && <label className="knowledge-picker" title="切换知识库会新建独立会话，保留原对话">
                    <BookOpen size={15} />
                    <select aria-label="对话知识库" disabled={!!generation || addingImage} value={active?.libraryId ?? ''} onChange={(e) => {
                      if (e.target.value === 'manage') setPage('knowledge')
                      else newChat(e.target.value || undefined)
                    }}>
                      <option value="">不使用知识库</option>
                      {active?.libraryId && !libraries.some((item) => item.id === active.libraryId) && <option disabled value={active.libraryId}>知识库不可用</option>}
                      {libraries.map((item) => <option key={item.id} value={item.id} title={displayPath(item.folder)}>{item.name}</option>)}
                      <option value="manage">管理知识库…</option>
                    </select>
                    <ChevronDown size={14} />
                  </label>}
                  <span className="composer-divider" aria-hidden="true" />
                  {active?.libraryId ? <span className="knowledge-mode">仅依据原文</span> : <>
                  {!studio && <button className={`composer-tool approval-toggle ${allowAll ? 'active' : ''}`} disabled={!!generation && !allowAll} aria-pressed={allowAll} title={allowAll ? '回车、表单提交和可识别的发送、发布仍需确认，点击恢复手动审批' : '工具逐次审批，点击切换为全部允许'} onClick={() => setApprovalMode(!allowAll)}><ShieldCheck size={16} /><span>{allowAll ? '全部允许' : '手动审批'}</span></button>}
                  <input ref={fileRef} type="file" accept="image/png,image/jpeg,image/webp" multiple hidden onChange={(event) => { const files = Array.from(event.target.files ?? []); event.target.value = ''; if (files.length) void attach(files) }} />
                  <button className="composer-tool" disabled={addingImage} aria-label="添加图片" title="添加图片" onClick={() => fileRef.current?.click()}><Paperclip size={16} /></button>
                  <button className="composer-tool" disabled={addingImage} aria-label="截图" title={desktopAvailable ? '拖框截图（Esc 取消，结果复制到剪贴板）' : '选择屏幕或窗口并截图'} onClick={() => void attach('screenshot')}><Scan size={16} /></button>
                  </>}
                </div>
                {generation
                  ? <button className="send-button stopping-button" disabled={stopping} aria-label="停止生成" title="停止生成" onClick={() => void stop()}><Square size={13} fill="currentColor" /></button>
                  : <button className="send-button" disabled={reviewing || !canSend || addingImage || regionStarting || region?.state === 'picking' || (!active?.text.trim() && !active?.attachments.length)} aria-label={drawing ? useAgent ? '编写提示词' : intent : connection || suspended ? '发送' : '模型未连接，无法发送'} title={drawing ? useAgent ? '编写提示词' : intent : connection ? '发送' : suspended ? '恢复聊天模型并发送' : '模型未连接'} onClick={() => void submit()}><ArrowUp size={16} /></button>}
              </div>
            </div>
          </div>
        </div>
      </main>
      {desktopAvailable && <KnowledgePage hidden={page !== 'knowledge'} libraries={libraries} onChange={setLibraries} connected={!!connection} blocked={!!generation || dailyBusy || connecting || !!loadingModelPath} onBusy={setWikiBusy} onAsk={newChat} />}
      {desktopAvailable && <DailyPage hidden={page !== 'daily'} connected={!!connection} blocked={!!generation || wikiBusy || connecting || !!loadingModelPath} onBusy={setDailyBusy} onOpen={(url) => {
        if (active?.libraryId) newChat()
        setPage('chat')
        setBrowserOpen(true)
        setReportUrl(url)
        void expandBrowser().catch((error) => setChatError(String(error)))
      }} />}
      <ModelsPage key={settings.engine} hidden={page !== 'models'} onEngine={openEngineSettings} onInstalling={setInstallingEngine} onNetwork={() => { setSettingsSection('network'); setPage('settings') }} connection={connection} port={port} onPort={setPort} onConnect={() => void connect()} connecting={connecting} loadingModelPath={loadingModelPath} blocked={!!generation || taskBusy}
        connectionError={connectionError || settingsError || modelsError}
        onDismissError={() => {
          if (connectionError) setConnectionError('')
          else if (settingsError) setSettingsError('')
          else setModelsError('')
        }}
        desktop={desktopAvailable} settings={settings} models={models} onSaveSettings={saveSettings} onRefresh={refreshModels} onStart={(next) => void start(next.modelPath, next)} onStop={() => void stopRuntime()} />
      <ImageModelsPage hidden={page !== 'imageModels'} settings={settings} busy={!!generation || connecting} onSave={saveSettings} />
      <ConsolePage key={`console-${settings.engine}`} hidden={page !== 'console'} connected={!!connection} drawing={!!generation?.image} engine={settings.engine} />
      <SettingsPage hidden={page !== 'settings'} section={settingsSection} onSection={setSettingsSection} theme={theme} onTheme={changeTheme} connection={connection} settings={settings} activeSettings={activeSettings} onSave={saveSettings} busy={connecting || !!generation || taskBusy || installingEngine} onRestart={() => { if (window.confirm('重启由本应用管理的模型？')) void start() }} />
    </div>
  )
}

export default App
