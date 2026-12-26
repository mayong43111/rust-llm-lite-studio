import { X } from 'lucide-react'

export function DismissibleAlert({ message, onDismiss }: { message: string; onDismiss: () => void }) {
  if (!message) return null
  return (
    <div className="dismissible-alert" role="alert">
      <span>{message}</span>
      <button type="button" className="icon-button" aria-label="关闭提示" title="关闭提示" onClick={onDismiss}><X size={14} /></button>
    </div>
  )
}
