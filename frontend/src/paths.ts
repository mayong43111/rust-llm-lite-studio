export function isStrata(path: string): boolean {
  return path.toLowerCase().endsWith('.strata')
}

export function displayPath(path: string): string {
  if (/^\\\\\?\\UNC\\/i.test(path)) return `\\\\${path.slice(8)}`
  if (/^\\\\\?\\[a-z]:\\/i.test(path)) return path.slice(4)
  return path
}

export function samePath(a: string, b: string): boolean {
  return displayPath(a).toLowerCase() === displayPath(b).toLowerCase()
}
