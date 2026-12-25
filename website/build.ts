import { cp, mkdir, rm } from 'node:fs/promises'
import { GROUPS, type Page } from './pages'
import { ACCENTS, css as color, rgb, variables } from './src/palette'
import { leaning } from './src/pixel'
import { sketch } from './src/sketch'

const SITE = process.env.SITE ?? 'https://komado.spreadsheets600.workers.dev'
const REPO = 'https://github.com/SpreadSheets600/Komado'
const here = import.meta.dir
const out = `${here}/dist`
const pages = GROUPS.flatMap((group) => group.pages)
const text = (path: string) => Bun.file(`${here}/${path}`).text()
const escape = (value: string) => Bun.escapeHTML(value)
const plain = (html: string) =>
  html
    .replace(/<[^>]+>/g, ' ')
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&quot;/g, '"')
    .replace(/&#(?:x27|39);/g, "'")
    .replace(/&amp;/g, '&')
    .replace(/\s+/g, ' ')
    .trim()

const icons = new Map<string, string>()
async function icon(name: string): Promise<string> {
  if (!icons.has(name)) {
    const svg = await Bun.file(`${here}/../assets/icons/${name}.svg`).text()
    icons.set(name, svg.replace(/<\?xml[^>]*>|<!--[\s\S]*?-->/g, '').replace(/<svg[^>]*>/, '<svg class="icon" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">').replace(/\s*\n\s*/g, ''))
  }
  return icons.get(name)!
}

async function filled(html: string): Promise<string> {
  const names = new Set([...html.matchAll(/\{\{([a-z0-9-]+)\}\}/g)].map((found) => found[1]!))
  for (const name of names) html = html.replaceAll(`{{${name}}}`, await icon(name))
  return html.replaceAll('REPO/', `${REPO}/`)
}

const address = (page: Page) => (page.slug === 'index' ? '/docs/' : `/docs/${page.slug}`)

function link(href: string, name: string, label: string, here: string) {
  return `<a class="entry" href="${href}"${href === here ? ' aria-current="page"' : ''}>{{${name}}}<span>${label}</span></a>`
}

function layout(options: { at: string; title: string; about: string; body: string; kind: string; script?: string }) {
  const { at, title, about, body, kind, script } = options
  const groups = GROUPS.map(
    (group) =>
      `<h2>${group.name}</h2>${group.pages.map((page) => link(address(page), page.icon, page.title, at)).join('')}`,
  ).join('')
  const swatches = ACCENTS.map(
    ([name, h, s, l]) =>
      `<button class="swatch" type="button" data-accent="${h},${s},${l}" aria-label="${name}" title="${name}"><i style="background:${color(rgb({ h, s, l }))}"></i></button>`,
  ).join('')
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<title>${escape(title)}</title>
<meta name="description" content="${escape(about)}">
<meta name="theme-color" content="#0d0b0a">
<meta property="og:type" content="website">
<meta property="og:title" content="${escape(title)}">
<meta property="og:description" content="${escape(about)}">
<meta property="og:image" content="${SITE}/preview.png">
<meta property="og:url" content="${SITE}${at}">
<meta name="twitter:card" content="summary_large_image">
<link rel="canonical" href="${SITE}${at}">
<link rel="icon" href="/icon.svg" type="image/svg+xml">
<link rel="preload" href="/fonts/Jersey20-Regular.woff2" as="font" type="font/woff2" crossorigin>
<link rel="preload" href="/fonts/BricolageGrotesque-Regular.woff2" as="font" type="font/woff2" crossorigin>
<link rel="stylesheet" href="/style.css">
<script src="/first.js"></script>
<script src="/${script ?? 'site.js'}" type="module"></script>
</head>
<body class="${kind}">
<canvas id="waves" aria-hidden="true"></canvas>
<a class="skip" href="#main">Skip to the page</a>
<button class="square fold" type="button" data-fold aria-label="Hide the sidebar" title="Hide the sidebar (Ctrl+B)">{{panel-left}}</button>
<div class="side" id="side">
<div class="brand"><a href="/">{{komado}}<span>Komado</span></a><button class="square close" type="button" data-menu aria-label="Close the menu">{{x}}</button></div>
<button class="field" type="button" data-search>{{search}}<span>Search</span><kbd>/</kbd></button>
<nav aria-label="Pages">
${link('/', 'house', 'Home', at)}
${link('/#get', 'arrow-down', 'Get Komado', at)}
${link(REPO, 'external-link', 'Source code', at)}
${groups}
</nav>
<div class="look" role="group" aria-label="Look"><div class="swatches">${swatches}</div><button class="square" type="button" data-light aria-pressed="false" aria-label="Light"><svg class="icon" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path fill-rule="evenodd" d="M4 2h16v2h2v16h-2v2H4v-2H2V4h2zM4 4v16h8V4z"/></svg></button></div>
</div>
<main id="main" tabindex="-1">
${body}
</main>
<div class="dock"><nav aria-label="Short">
${link('/', 'house', 'Home', at)}
${link('/docs/', 'book-open', 'Docs', kind === 'docs' ? '/docs/' : at)}
${link('/#get', 'download', 'Get', at)}
<button class="entry" type="button" data-menu aria-expanded="false" aria-controls="side">{{list}}<span>Pages</span></button>
</nav><button class="square" type="button" data-search aria-label="Search">{{search}}</button></div>
<dialog id="search" aria-label="Search">
<label class="field">{{search}}<input type="text" enterkeyhint="search" placeholder="Search the docs, typos are fine" autocomplete="off" spellcheck="false" aria-label="Search the docs"><kbd>Esc</kbd></label>
<div class="found" aria-live="polite"></div>
</dialog>
</body>
</html>
`
}

const rows = (code: string) => plain(code.replace(/\n/g, ' ¶ ')).split('¶').map((row) => row.trim()).filter(Boolean)

function talk(code: string): string {
  return `<ol class="talk">${rows(code)
    .map((row) => {
      const [, from, to, said] = row.match(/^(.+?) > (.+?): (.+)$/) ?? []
      if (!said) throw new Error(`This is not a line of a talk: ${row}`)
      return `<li><b>${escape(from!)}<i>{{arrow-right}}</i>${escape(to!)}</b><span>${escape(said).replace(/`([^`]+)`/g, '<code>$1</code>')}</span></li>`
    })
    .join('')}</ol>`
}

type Entry = { title: string; page: string; href: string; text: string }
const index: Entry[] = []

async function doc(page: Page, at: number): Promise<string> {
  let html = Bun.markdown.html(await text(`docs/${page.slug}.md`), { headings: { ids: true } })
  html = html.replace(/<pre><code class="language-talk">([\s\S]*?)<\/code><\/pre>/g, (_, code) => talk(code))
  html = html.replace(/<pre><code class="language-sketch">([\s\S]*?)<\/code><\/pre>/g, (_, code) => sketch(rows(code)))
  html = html.replace(/<table>[\s\S]*?<\/table>/g, (table) => `<div class="wide" tabindex="0" role="region" aria-label="Table">${table}</div>`)
  html = html.replace(/<pre>/g, '<pre tabindex="0">')
  const parts = html.split(/(?=<h2 id=)/)
  const heads: [string, string][] = []
  for (const part of parts) {
    const head = part.match(/^<h2 id="([^"]+)">([\s\S]*?)<\/h2>/)
    if (head) heads.push([head[1]!, plain(head[2]!)])
    index.push({
      title: head ? plain(head[2]!) : page.title,
      page: page.title,
      href: head ? `${address(page)}#${head[1]}` : address(page),
      text: plain(part.replace(/^<h2[\s\S]*?<\/h2>/, '')),
    })
  }
  const [before, after] = [pages[at - 1], pages[at + 1]]
  const step = (to: Page | undefined, word: string, name: string) =>
    to ? `<a class="${name}" href="${address(to)}"><small>${word}</small><b>${to.title}</b></a>` : '<span></span>'
  const has = html.includes('<details')
  const body = `<article>
<header><h1>${page.title}</h1><p>${page.about}</p>${
    has
      ? `<div class="depth" role="group" aria-label="How much to show"><button type="button" data-depth="idea" aria-pressed="true">The idea</button><button type="button" data-depth="all" aria-pressed="false">All the details</button></div>`
      : ''
  }</header>
<div class="prose">${html}</div>
<nav class="steps" aria-label="Before and after">${step(before, 'Before', 'before')}${step(after, 'Next', 'after')}</nav>
</article>
${heads.length > 1 ? `<nav class="toc" aria-label="On this page"><h2>On this page</h2>${heads.map(([id, name]) => `<a href="#${id}">${escape(name)}</a>`).join('')}</nav>` : ''}`
  return filled(layout({ at: address(page), title: `${page.title} · Komado`, about: page.about, body, kind: 'docs' }))
}

await rm(out, { recursive: true, force: true })
await mkdir(`${out}/docs`, { recursive: true })
await cp(`${here}/public`, out, { recursive: true })
await cp(`${here}/../assets/icons/LICENSE`, `${out}/icons-license.txt`)

const bundle = await Bun.build({ entrypoints: ['first', 'site', 'home'].map((name) => `${here}/src/${name}.ts`), outdir: out, minify: true, target: 'browser' })
if (!bundle.success) throw new AggregateError(bundle.logs)

const [, h, s, l] = ACCENTS[0]!
const style = (await text('src/style.css'))
  .replace('/*dark*/', variables({ h, s, l }, false))
  .replace('/*light*/', variables({ h, s, l }, true))
  .replace(/leaning\((\d+), (\d+)\)/g, (_, steps, across) => leaning(+steps, +across))
await Bun.write(`${out}/style.css`, style)

const about = 'A free player and reader for anime, manga and novels on Windows, Linux, macOS and Android, that takes its colour from whatever you open.'
await Bun.write(`${out}/index.html`, await filled(layout({ at: '/', title: 'Komado: anime, manga and novels in one window', about, body: await text('src/home.html'), kind: 'home', script: 'home.js' })))
const lost = `<article class="lost"><div class="cat asleep" role="img" aria-label="A cat, asleep"></div><h1>Nothing is here</h1><p>The page moved, or it never was. The cat did not notice either.</p><p><a class="button" href="/">Go home</a></p></article>`
await Bun.write(`${out}/404.html`, await filled(layout({ at: '/404', title: 'Nothing is here · Komado', about, body: lost, kind: 'docs' })))
for (const [at, page] of pages.entries()) await Bun.write(`${out}/docs/${page.slug}.html`, await doc(page, at))
await Bun.write(`${out}/search.json`, JSON.stringify(index))
await Bun.write(`${out}/robots.txt`, `User-agent: *\nAllow: /\nSitemap: ${SITE}/sitemap.txt\n`)
await Bun.write(`${out}/sitemap.txt`, ['/', ...pages.map(address)].map((at) => SITE + at).join('\n'))

const ids = new Map<string, Set<string>>()
const written = [...new Bun.Glob('**/*.html').scanSync(out)]
for (const file of written) {
  const html = await Bun.file(`${out}/${file}`).text()
  ids.set(`/${file.replace(/(index)?\.html$/, '')}`, new Set([...html.matchAll(/ id="([^"]+)"/g)].map((found) => found[1]!)))
}
const broken: string[] = []
for (const file of written) {
  const at = `/${file.replace(/(index)?\.html$/, '')}`
  const html = await Bun.file(`${out}/${file}`).text()
  for (const [, to] of html.matchAll(/(?:href|src)="((?:\/|#)[^"]*)"/g)) {
    const [path, id] = to!.split('#') as [string, string?]
    const known = ids.get(path || at)
    if (known ? id && !known.has(id) : !(await Bun.file(out + path).exists())) broken.push(`${file}: ${to}`)
  }
}
if (broken.length) throw new Error(`These links go nowhere:\n${[...new Set(broken)].join('\n')}`)
console.log(`${written.length} pages in website/dist`)
