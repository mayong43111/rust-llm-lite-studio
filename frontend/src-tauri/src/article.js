// oxlint-disable-next-line no-unused-vars
function readArticle() {
  const containers = document.querySelectorAll('[itemprop=articleBody],article,.article-content,.article_content,.left_zw,.content_text,#content,main')
  function paragraphs(root) {
    const seen = new Set()
    for (const p of root.querySelectorAll('p')) {
      if (!p.getClientRects().length || getComputedStyle(p).visibility !== 'visible' ||
          p.closest('aside,nav,footer,form,[hidden],[aria-hidden=true],.ad,.ads,.related')) continue
      const text = p.innerText.replace(/\s+/g, ' ').trim()
      if (text && !p.querySelector('a')?.innerText.includes(text)) seen.add(text)
    }
    return [...seen].join('\n')
  }
  for (const root of [...containers, document.body]) {
    const text = paragraphs(root)
    if (text.length >= 40) return { url: location.href, text }
  }
  return { url: location.href, text: '' }
}
