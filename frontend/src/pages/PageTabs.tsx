import type { KeyboardEvent } from 'react'

type Tab<T extends string> = { id: T; label: string }

export function PageTabs<T extends string>({ id, label, tabs, selected, onSelect }: {
  id: string
  label: string
  tabs: Tab<T>[]
  selected: T
  onSelect: (tab: T) => void
}) {
  function onKeyDown(event: KeyboardEvent<HTMLButtonElement>, index: number) {
    let next = index
    if (event.key === 'ArrowRight') next = (index + 1) % tabs.length
    else if (event.key === 'ArrowLeft') next = (index - 1 + tabs.length) % tabs.length
    else if (event.key === 'Home') next = 0
    else if (event.key === 'End') next = tabs.length - 1
    else return

    event.preventDefault()
    onSelect(tabs[next].id)
    event.currentTarget.parentElement?.querySelectorAll<HTMLButtonElement>('[role="tab"]')[next]?.focus()
  }

  return <div className="page-tabs" role="tablist" aria-label={label}>
    {tabs.map((tab, index) => <button key={tab.id} id={`${id}-tab-${tab.id}`} role="tab" aria-selected={selected === tab.id} aria-controls={`${id}-panel`} tabIndex={selected === tab.id ? 0 : -1} className={selected === tab.id ? 'selected' : ''} onClick={() => onSelect(tab.id)} onKeyDown={(event) => onKeyDown(event, index)}>{tab.label}</button>)}
  </div>
}
