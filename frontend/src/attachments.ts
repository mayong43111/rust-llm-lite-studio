export type Attachment = { id: string; name: string }

const DATABASE = 'lite-assistant.attachments.v1'
const STORE = 'images'
const MAX_FILE = 20 * 1024 * 1024
const MAX_ENCODED = 2 * 1024 * 1024

function database(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(DATABASE, 1)
    request.onupgradeneeded = () => request.result.createObjectStore(STORE)
    request.onsuccess = () => resolve(request.result)
    request.onerror = () => reject(new Error(`无法打开附件存储：${request.error?.message ?? '未知错误'}`))
    request.onblocked = () => reject(new Error('附件存储被其他窗口占用。'))
  })
}

async function transaction<T>(mode: IDBTransactionMode, operation: (store: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const db = await database()
  return new Promise((resolve, reject) => {
    const tx = db.transaction(STORE, mode)
    const request = operation(tx.objectStore(STORE))
    tx.oncomplete = () => { db.close(); resolve(request.result) }
    tx.onabort = () => { db.close(); reject(new Error(`附件存储失败：${tx.error?.message ?? '事务已取消'}`)) }
    tx.onerror = () => { db.close(); reject(new Error(`附件存储失败：${tx.error?.message ?? '未知错误'}`)) }
  })
}

export async function readImage(id: string): Promise<string> {
  const result: unknown = await transaction('readonly', (store) => store.get(id))
  if (typeof result !== 'string' || !/^data:image\/(jpeg|png);base64,/.test(result)) {
    throw new Error('本地图片附件不存在或已损坏。')
  }
  return result
}

export async function deleteImages(ids: string[]): Promise<void> {
  for (const id of ids) await transaction('readwrite', (store) => store.delete(id))
}

export async function addImage(blob: Blob, name: string): Promise<Attachment> {
  if (!['image/png', 'image/jpeg', 'image/webp'].includes(blob.type) || blob.size > MAX_FILE) {
    throw new Error('请选择不超过 20 MiB 的 PNG、JPEG 或 WebP 图片。')
  }
  const image = await createImageBitmap(blob)
  let data: string
  try {
    if (!image.width || !image.height || image.width * image.height > 32_000_000) {
      throw new Error('图片尺寸无效或超过 3200 万像素。')
    }
    const scale = Math.min(1, 1536 / Math.max(image.width, image.height))
    const canvas = document.createElement('canvas')
    canvas.width = Math.max(1, Math.round(image.width * scale))
    canvas.height = Math.max(1, Math.round(image.height * scale))
    const context = canvas.getContext('2d')
    if (!context) throw new Error('无法处理图片。')
    context.fillStyle = '#fff'
    context.fillRect(0, 0, canvas.width, canvas.height)
    context.drawImage(image, 0, 0, canvas.width, canvas.height)
    data = canvas.toDataURL('image/jpeg', 0.82)
    if (data.length > MAX_ENCODED || !data.startsWith('data:image/jpeg;base64,')) throw new Error('处理后的图片过大，请先压缩。')
  } finally { image.close() }
  return storeImage(data, name)
}

export async function storeImage(data: string, name: string): Promise<Attachment> {
  const attachment = { id: crypto.randomUUID(), name }
  await transaction('readwrite', (store) => store.put(data, attachment.id))
  return attachment
}

export async function captureScreen(): Promise<Blob | null> {
  if (!navigator.mediaDevices?.getDisplayMedia) throw new Error('当前环境不支持屏幕捕获。')
  const stream = await navigator.mediaDevices.getDisplayMedia({ video: true, audio: false }).catch((error: unknown) => {
    if (error instanceof DOMException && (error.name === 'NotAllowedError' || error.name === 'AbortError')) return null
    throw error
  })
  if (!stream) return null
  try {
    const video = document.createElement('video')
    video.muted = true
    video.playsInline = true
    video.srcObject = stream
    await video.play()
    if (!video.videoWidth || !video.videoHeight) throw new Error('无法读取屏幕画面。')
    const canvas = document.createElement('canvas')
    const scale = Math.min(1, 1536 / Math.max(video.videoWidth, video.videoHeight))
    canvas.width = Math.max(1, Math.round(video.videoWidth * scale))
    canvas.height = Math.max(1, Math.round(video.videoHeight * scale))
    const context = canvas.getContext('2d')
    if (!context) throw new Error('无法处理截图。')
    context.drawImage(video, 0, 0, canvas.width, canvas.height)
    return await new Promise<Blob>((resolve, reject) => canvas.toBlob((blob) => blob ? resolve(blob) : reject(new Error('截图保存失败。')), 'image/png'))
  } finally { stream.getTracks().forEach((track) => track.stop()) }
}
