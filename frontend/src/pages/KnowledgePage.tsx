import { useEffect, useRef, useState } from 'react'
import { BookOpen, ChevronLeft, ChevronRight, FileText, FolderPlus, List, MessageCircle, Pencil, RefreshCw, Search, Sparkles, Trash2 } from 'lucide-react'
import Markdown from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { knowledgeDelete, knowledgeEdit, knowledgeGenerate, knowledgeImport, knowledgeList, knowledgeRead, knowledgeSavePage, stopChat, type Library, type WikiPage } from '../backend'
import { displayPath } from '../paths'
import './KnowledgePage.css'

type Props = {
  hidden: boolean
  libraries: Library[]
  onChange: (libraries: Library[]) => void
  onAsk: (id: string) => void
  connected: boolean
  blocked: boolean
  onBusy: (busy: boolean) => void
}

export function KnowledgePage({ hidden, libraries, onChange, onAsk, connected, blocked, onBusy }: Props) {
  const [selected, setSelected] = useState('')
  const [name, setName] = useState('')
  const [filter, setFilter] = useState('')
  const [pages, setPages] = useState<WikiPage[]>([])
  const [page, setPage] = useState(0)
  const [file, setFile] = useState<number>()
  const [original, setOriginal] = useState('')
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const [request, setRequest] = useState('')
  const [loading, setLoading] = useState(true)
  const [importing, setImporting] = useState(false)
  const [reading, setReading] = useState(false)
  const dialog = useRef<HTMLDialogElement>(null)
  const [editor, setEditor] = useState<'library' | 'page'>('library')
  const [editName, setEditName] = useState('')
  const [markdown, setMarkdown] = useState('')
  const [editError, setEditError] = useState('')
  const library = libraries.find((item) => item.id === selected) ?? libraries[0]
  const current = pages[page]
  const busy = loading || !!request

  useEffect(() => {
    let valid = true
    knowledgeList().then((items) => { if (valid) onChange(items) })
      .catch((e) => { if (valid) setError(String(e)) })
      .finally(() => { if (valid) setLoading(false) })
    return () => { valid = false }
  }, [onChange])

  function selectLibrary(id: string) {
    setSelected(id)
    setPages([])
    setPage(0)
    setFile(undefined)
    setFilter('')
    setError('')
    setNotice('')
    setReading(false)
    setImporting(false)
  }

  function openPage(index: number) {
    setPage(index)
    setFile(undefined)
  }

  function openFile(index: number) {
    setOriginal('')
    setFile(index)
  }

  useEffect(() => {
    let valid = true
    if (library) knowledgeRead(library.id).then((items) => { if (valid) setPages(items) })
      .catch((e) => { if (valid) setError(String(e)) })
    return () => { valid = false }
  }, [library])

  useEffect(() => {
    let valid = true
    if (library && file !== undefined) knowledgeRead(library.id, file)
      .then((items) => { if (valid) setOriginal(items[0].markdown) })
      .catch((e) => { if (valid) setError(String(e)) })
    return () => { valid = false }
  }, [library, file])

  async function generate(item: Library) {
    const id = crypto.randomUUID()
    setError('')
    setNotice('正在整理 Wiki…')
    setRequest(id)
    onBusy(true)
    try {
      const state = await knowledgeGenerate(item.id, id, setNotice)
      if (state === 'completed') {
        setPages(await knowledgeRead(item.id))
        setFile(undefined)
        setPage(0)
        setFilter('')
      }
      setNotice(state === 'completed' ? 'Wiki 已更新' : '已停止，下次整理会复用已完成的页面。')
    } catch (e) { setNotice(''); setError(String(e)) }
    finally { setRequest(''); onBusy(false) }
  }

  async function ingest(existing?: Library) {
    setLoading(true)
    setNotice('正在读取文件夹…')
    setError('')
    try {
      const item = await knowledgeImport(existing?.name ?? name, existing?.id)
      setNotice('')
      if (!item) return
      onChange([item, ...libraries.filter((entry) => entry.id !== item.id)])
      selectLibrary(item.id)
      setName('')
      setNotice(`已索引 ${item.files.length} 份资料${connected ? '，可整理 Wiki 或直接问答。' : '，连接模型后可整理 Wiki 或直接问答。'}`)
    } catch (e) { setNotice(''); setError(String(e)) }
    finally { setLoading(false) }
  }

  const matches = (text: string) => text.toLowerCase().includes(filter.trim().toLowerCase())
  const title = file !== undefined ? library?.files[file] : current?.edit ? current.title : current?.markdown.match(/^#[ \t]+([^\n]+)/)?.[1] || current?.title
  // Older generated pages ended with model-written filenames. Use the actual source mapping instead.
  const body = file !== undefined ? original : current?.edit ? current.markdown : current?.markdown
    .replace(/^#\s+[^\n]+\n?/, '')
    .replace(/(?:^|\n)>?\s*来源[：:][^\n]*\.md\s*$/i, '')
  const sources = current?.edit?.sources ?? (current && library ? library.files.slice(current.first, current.last + 1) : [])

  function edit(kind: 'library' | 'page') {
    setEditor(kind)
    setEditName(kind === 'library' ? library.name : current.title)
    setMarkdown(kind === 'page' ? body ?? '' : '')
    setEditError('')
    dialog.current?.showModal()
  }

  async function applyEdit(action: 'save' | 'folder' | 'delete') {
    if (busy || blocked || !library) return
    setLoading(true)
    setEditError('')
    try {
      if (action === 'delete') {
        if (!await knowledgeDelete(library.id)) return
        const remaining = libraries.filter((item) => item.id !== library.id)
        onChange(remaining)
        selectLibrary(remaining[0]?.id ?? '')
        setNotice('已删除知识库，原始文档和历史对话已保留。')
      } else if (editor === 'page') {
        const saved = await knowledgeSavePage(library.id, library.revision, page, editName, markdown)
        setPages(pages.map((item, i) => i === page ? saved : item))
        setFilter('')
        setNotice('Wiki 页面已保存。知识库问答仍以原始资料为准。')
      } else {
        const saved = await knowledgeEdit(library.id, editName, action === 'folder')
        if (!saved) return
        onChange(libraries.map((item) => item.id === library.id ? saved : item))
        if (saved.id !== library.id) selectLibrary(saved.id)
        setNotice(saved.id !== library.id ? `已重新索引 ${saved.files.length} 份资料，请重新整理 Wiki。` : '已更新知识库名称。')
      }
      setError('')
      dialog.current?.close()
    } catch (e) { setEditError(String(e)) }
    finally { setLoading(false) }
  }

  return <main className="main-panel knowledge" hidden={hidden}>
    <header className="knowledge-tools">
      {library && <>
        <button className="icon-button" title={reading ? '展开目录' : '收起目录'} aria-label="切换目录" aria-expanded={!reading} onClick={() => setReading(!reading)}><List size={18} /></button>
        <select aria-label="浏览知识库" title={displayPath(library.folder)} value={library.id} disabled={busy} onChange={(e) => selectLibrary(e.target.value)}>
          {libraries.map((item) => <option key={item.id} value={item.id}>{item.name}</option>)}
        </select>
        <button className="icon-button" title="编辑或删除知识库" aria-label="编辑知识库" disabled={busy || blocked} onClick={() => edit('library')}><Pencil size={15} /></button>
        <button className="icon-button" title="导入新知识库" aria-label="导入新知识库" aria-expanded={importing} disabled={busy || blocked} onClick={() => setImporting(!importing)}><FolderPlus size={17} /></button>
        <button className="icon-button" title="重新扫描资料文件夹" aria-label="重新扫描" disabled={busy || blocked} onClick={() => void ingest(library)}><RefreshCw size={15} /></button>
        <span className="knowledge-spacer" />
        {request ? <button className="secondary-button" onClick={async () => {
          try { if (!await stopChat(request)) setError('未能停止，请重试。') } catch (e) { setError(String(e)) }
        }}>停止整理</button> : <button className="secondary-button" title={connected ? '根据原文整理 Wiki' : '请先启动本地模型'} disabled={busy || !connected || blocked || !library.files.length} onClick={() => void generate(library)}><Sparkles size={14} />整理 Wiki</button>}
        <button className="primary-button" disabled={!library.files.length || busy || blocked} onClick={() => onAsk(library.id)}><MessageCircle size={15} />知识库问答</button>
      </>}
      {!library && <div className="page-title"><BookOpen size={18} />个人知识库</div>}
    </header>
    <dialog className={`knowledge-editor ${editor}`} ref={dialog} aria-labelledby="knowledge-editor-heading" onCancel={(e) => { if (loading) e.preventDefault() }}>
      <form onSubmit={(e) => { e.preventDefault(); void applyEdit('save') }}>
        <h2 id="knowledge-editor-heading">{editor === 'library' ? '编辑知识库' : '编辑 Wiki 页面'}</h2>
        <label>{editor === 'library' ? '知识库名称' : '页面标题'}
          <input required maxLength={editor === 'library' ? 48 : 120} disabled={loading} value={editName} onChange={(e) => setEditName(e.target.value)} />
        </label>
        {editor === 'library' ? <>
          <div>资料文件夹<p>{library && displayPath(library.folder)}</p></div>
          <button className="secondary-button" type="button" disabled={busy || blocked || !editName.trim()} onClick={() => void applyEdit('folder')}>更换文件夹并重新索引…</button>
        </> : <label>Markdown 正文
          <textarea required disabled={loading} value={markdown} onChange={(e) => setMarkdown(e.target.value)} />
        </label>}
        {editError && <div className="storage-error" role="alert">{editError}</div>}
        <div className="knowledge-editor-actions">
          {editor === 'library' && <button type="button" className="text-button" disabled={busy || blocked} onClick={() => void applyEdit('delete')}><Trash2 size={14} />删除知识库</button>}
          <span className="knowledge-spacer" />
          <button className="secondary-button" type="button" disabled={loading} onClick={() => dialog.current?.close()}>取消</button>
          <button className="primary-button" disabled={busy || blocked || !editName.trim() || (editor === 'page' && !markdown.trim())}>{loading ? '处理中…' : '保存'}</button>
        </div>
      </form>
    </dialog>
    {(!library || importing) && <div className="knowledge-tools">
      <input placeholder="库名（默认文件夹名）" aria-label="新库名称" value={name} maxLength={48} disabled={busy} onChange={(e) => setName(e.target.value)} />
      <button className="primary-button" disabled={busy || blocked} onClick={() => void ingest()}><FolderPlus size={15} />导入文件夹</button>
    </div>}
    {notice && <div className="knowledge-note" role="status">{notice}</div>}
    {error && <div className="storage-error" role="alert">{error}</div>}
    {!library ? <section className="knowledge-empty">
      <BookOpen size={36} /><h2>一个文件夹，一个知识库</h2>
      <p>支持 Markdown、TXT、文本 PDF、DOCX、PPTX、XLSX、XLS、CSV、HTML 和 EPUB。文档在本机转换，原文件不会被修改。</p>
      <p>索引完成即可基于原文提问；连接本地模型后点击「整理 Wiki」，自动生成条目和跨文档总览。</p>
    </section> : <div className="knowledge-body">
      <aside hidden={reading} aria-label="知识库目录">
        <label className="knowledge-filter"><Search size={14} /><input type="search" aria-label="筛选页面和文件" placeholder="搜索目录" value={filter} onChange={(e) => setFilter(e.target.value)} /></label>
        <div className="wiki-entries" key={library.id}>
          <h3>Wiki 目录 <span className="wiki-count">{pages.length}</span></h3>
          {pages.map((item, i) => matches(item.title) && <button key={i} title={item.edit ? `手动编辑 · ${item.title}` : item.title} aria-current={file === undefined && page === i} onClick={() => openPage(i)}>
            {item.edit ? <Pencil size={14} /> : i === 0 ? <BookOpen size={15} /> : <span className="wiki-index">{String(i).padStart(2, '0')}</span>}
            <span className="wiki-label">{item.title}</span>
          </button>)}
          {filter.trim() && !pages.some((item) => matches(item.title)) && <p>没有匹配的页面</p>}
          <details key={`${!!filter}:${!!pages.length}`} open={!pages.length || !!filter}>
            <summary><ChevronRight size={14} />原始资料 <span className="wiki-count">{library.files.length}</span></summary>
            {library.files.map((path, i) => matches(path) && <button key={path} title={path} aria-current={file === i} onClick={() => { if (file !== i) openFile(i) }}>
              <FileText size={14} /><span className="wiki-label">{path}</span>
            </button>)}
            {filter.trim() && !library.files.some(matches) && <p>没有匹配的资料</p>}
          </details>
        </div>
      </aside>
      <article key={`${library.id}:${page}:${file}`} className="assistant">
        {!!library.warnings.length && <details><summary>未导入 {library.warnings.length} 份资料</summary>{library.warnings.map((text) => <p key={text}>{text}</p>)}</details>}
        {title ? <>
          <div className="wiki-meta">
            {file === undefined ? <><BookOpen size={14} />{library.name} / {current?.title === title ? 'Wiki' : current?.title} · {page + 1} / {pages.length}</> :
              <button className="text-button" onClick={() => openPage(page)}><ChevronLeft size={14} />返回 Wiki</button>}
            {file === undefined && current && <button className="text-button wiki-edit" disabled={busy || blocked} onClick={() => edit('page')}><Pencil size={14} />编辑页面</button>}
          </div>
          <h1>{title}</h1>
          <div className="message-content">
            {file !== undefined && /\.txt$/i.test(title) ? <div className="wiki-text">{body}</div> :
              <Markdown remarkPlugins={[remarkGfm]} components={{
                img: ({ alt }) => <span>{alt}</span>,
                a: ({ children }) => <span>{children}</span>,
                table: ({ children }) => <div className="markdown-table"><table>{children}</table></div>,
              }}>{body}</Markdown>}
          </div>
          {file === undefined && current && <footer>
            <h3>关联原文</h3>
            {sources.map((path, i) => {
              const index = current.edit ? library.files.indexOf(path) : current.first + i
              return <button className="wiki-source" key={path} disabled={index < 0} onClick={() => openFile(index)}><FileText size={14} />{path}{index < 0 && '（已移除）'}</button>
            })}
            <nav aria-label="Wiki 翻页">
              {page > 0 && <button onClick={() => openPage(page - 1)}><ChevronLeft size={14} />{pages[page - 1].title}</button>}
              {page + 1 < pages.length && <button onClick={() => openPage(page + 1)}>{pages[page + 1].title}<ChevronRight size={14} /></button>}
            </nav>
          </footer>}
        </> : <><h2>已索引 {library.files.length} 份资料</h2><p>选择左侧文件阅读原文，或新建知识库对话。{!connected && '请先在模型管理中启动模型。'}</p>
          <p>点击「整理 Wiki」自动提炼主题并合并多份资料。更改源文件后请重新扫描。</p></>}
      </article>
    </div>}
  </main>
}
