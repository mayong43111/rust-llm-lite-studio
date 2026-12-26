import { Channel, invoke } from '@tauri-apps/api/core'
import type { NetworkOptions } from './backend'

export type ImageMode = '自动' | '聊天' | '画图' | '改图'

export function imageIntent(mode: ImageMode, text: string, attached: boolean, history: boolean) {
  if (mode !== '自动') return mode
  const prompt = text.trim().replace(/^(?:请|麻烦|帮我|给我|再|我想要|能不能|可以|一下|\s)+/, '')
  if (/^(?:改图|修图|(?:编辑|修改)(?:这张|上一张|刚才的|附件中的)?(?:图|照片)|重绘|把(?:这|上|刚才|附件|图中|照片|图片).*(?:改|换|变|去|加|删|调)|edit (?:this|the|my) (?:image|photo))/i.test(prompt)) return '改图'
  if ((attached || history) && /^(?:(?:把|将).{1,32}(?:改成|换成|变成|去掉|换为|改为|调亮|调暗)|换成|改成|改为|变成|去掉|移除|换个背景|换掉|加上|背景换|背景改|调亮|调暗|make it )/i.test(prompt)) return '改图'
  if (/^(?:画图|绘图|生图|文生图|画[一幅张个只出下]|绘制|生成(?:一[幅张个])?.{0,24}(?:图片|图像|插画|海报|照片|壁纸|头像|风景图|张图)|生成一张|draw |generate (?:a |an )?(?:image|picture))/i.test(prompt)) return attached ? '改图' : '画图'
  return '聊天'
}

export function generateImage(options: { requestId: string; prompt: string; directory: string; components: { model: string; encoder: string; vae: string; lora: string }; images: string[]; steps: number; size: number }, onProgress: (message: string) => void) {
  const progress = new Channel<string>()
  progress.onmessage = onProgress
  return invoke<{ image: string | null; warning: string | null; timing: string }>('generate_image', { options, progress })
}

export const stopImage = (requestId: string) => invoke<boolean>('stop_image', { requestId })
export const imagePrompt = (requestId: string, instruction: string, images: string[]) =>
  invoke<string | null>('image_prompt', { requestId, instruction, images })
export const imageDefaults = () => invoke<[string, string[], boolean]>('image_defaults')
export const pauseImageDownload = () => invoke<void>('pause_image_download')

export function downloadImageBundle(directory: string, options: NetworkOptions, onProgress: (message: string) => void) {
  const progress = new Channel<string>()
  progress.onmessage = onProgress
  return invoke<void>('download_image_bundle', { directory, options, progress })
}
