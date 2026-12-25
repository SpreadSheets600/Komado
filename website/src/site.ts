import { variables, type Hsl } from './palette'
import { chance } from './pixel'
import { find, type Named } from './search'
import { Waves } from './waves'

export const still = matchMedia('(prefers-reduced-motion: reduce)')
const root = document.documentElement
const lit = matchMedia('(prefers-color-scheme: light)')
const all = <T extends Element>(what: string, within: ParentNode = document) => [...within.querySelectorAll<T>(what)]
const one = <T extends Element>(what: string, within: ParentNode = document) => within.querySelector<T>(what)!

export const waves = new Waves(one<HTMLCanvasElement>('#waves'), still)

const isLight = () => (root.dataset.light ? root.dataset.light === 'true' : lit.matches)
const VERMILION: Hsl = { h: 0.028, s: 0.78, l: 0.58 }
let shown = VERMILION
let easing = 0

function wear(seed: Hsl) {
  shown = seed
  root.style.cssText = variables(seed, isLight())
  one<HTMLMetaElement>('meta[name=theme-color]').content = getComputedStyle(root).getPropertyValue('--bg')
  waves.recolor()
}

export function wearSlowly(target: Hsl, keep = true) {
  cancelAnimationFrame(easing)
  if (keep) localStorage.setItem('accent', [target.h, target.s, target.l].map((v) => v.toFixed(3)).join(','))
  for (const swatch of all<HTMLElement>('[data-accent]')) {
    swatch.setAttribute('aria-pressed', String(swatch.dataset.accent === [target.h, target.s, target.l].join(',')))
  }
  if (still.matches) return wear(target)
  let before = performance.now()
  const step = (now: number) => {
    const part = 1 - Math.exp((-6 * (now - before)) / 1000)
    before = now
    const turn = ((target.h - shown.h + 1.5) % 1) - 0.5
    const near = Math.abs(turn) + Math.abs(target.s - shown.s) + Math.abs(target.l - shown.l) < 0.01
    if (near) return wear(target)
    wear({
      h: (shown.h + turn * part + 1) % 1,
      s: shown.s + (target.s - shown.s) * part,
      l: shown.l + (target.l - shown.l) * part,
    })
    easing = requestAnimationFrame(step)
  }
  easing = requestAnimationFrame(step)
}

const kept = localStorage.getItem('accent')?.split(',').map(Number)
if (kept?.length === 3 && kept.every(Number.isFinite)) shown = { h: kept[0]!, s: kept[1]!, l: kept[2]! }

const toggle = one<HTMLButtonElement>('[data-light]:not(html)')
const tellLight = () => toggle.setAttribute('aria-pressed', String(isLight()))
toggle.addEventListener('click', () => {
  root.dataset.light = String(!isLight())
  localStorage.setItem('light', root.dataset.light)
  tellLight()
  wear(shown)
})
lit.addEventListener('change', () => {
  tellLight()
  wear(shown)
})
tellLight()

for (const swatch of all<HTMLElement>('[data-accent]')) {
  swatch.addEventListener('click', () => {
    const [h, s, l] = swatch.dataset.accent!.split(',').map(Number) as [number, number, number]
    wearSlowly({ h, s, l })
  })
}

const side = one<HTMLElement>('#side')
const narrow = matchMedia('(max-width: 999px)')
const menus = all<HTMLButtonElement>('[data-menu]')
let opener: HTMLElement | null = null
function menu(open: boolean) {
  side.classList.toggle('open', open)
  one<HTMLElement>('#main').inert = open
  for (const button of menus) button.setAttribute('aria-expanded', String(open))
  if (open) one<HTMLElement>('.close').focus()
  else opener?.focus()
}
for (const button of menus) {
  button.addEventListener('click', () => {
    const open = !side.classList.contains('open')
    if (open) opener = button
    menu(open)
  })
}
side.addEventListener('click', (event) => {
  if (narrow.matches && (event.target as Element).closest('a')) menu(false)
})
narrow.addEventListener('change', () => side.classList.contains('open') && menu(false))
const folder = one<HTMLButtonElement>('[data-fold]')
const tellFolded = () => {
  const what = `${'folded' in root.dataset ? 'Show' : 'Hide'} the sidebar`
  folder.setAttribute('aria-label', what)
  folder.title = `${what} (Ctrl+B)`
}
function fold() {
  if (root.toggleAttribute('data-folded')) localStorage.setItem('folded', 'yes')
  else localStorage.removeItem('folded')
  tellFolded()
}
folder.addEventListener('click', fold)
tellFolded()
one<HTMLElement>('nav [aria-current]', side)?.scrollIntoView({ block: 'nearest' })

type Entry = Named & { title: string; page: string; href: string; text: string }
const dialog = one<HTMLDialogElement>('#search')
const input = one<HTMLInputElement>('input', dialog)
const list = one<HTMLElement>('.found', dialog)
let entries: Promise<Entry[]> | undefined

const load = async (): Promise<Entry[]> => {
  const answer = await fetch('/search.json')
  if (!answer.ok) throw new Error(`The search came back with ${answer.status}`)
  const known: Omit<Entry, 'names' | 'about'>[] = await answer.json()
  return known.map((entry) => ({ ...entry, names: [entry.title, `${entry.page} ${entry.title}`], about: entry.text }))
}

function note(text: string) {
  const line = document.createElement('p')
  line.textContent = text
  list.replaceChildren(line)
}

async function look() {
  const asked = input.value
  if (!asked.trim()) return note('Try “sync”, “security” or “dither”.')
  let known: Entry[]
  try {
    known = await (entries ??= load())
  } catch {
    entries = undefined
    return note('The search did not load. Check your connection and type again.')
  }
  if (asked !== input.value) return
  const found = find(known, asked).slice(0, 12)
  if (!found.length) return note(`Nothing here says “${asked}”.`)
  list.replaceChildren(
    ...found.map(({ item }) => {
      const link = document.createElement('a')
      link.href = item.href
      const title = document.createElement('b')
      title.textContent = item.title
      const where = document.createElement('small')
      where.textContent = item.title === item.page ? `${item.text.slice(0, 90)}…` : item.page
      link.append(title, where)
      return link
    }),
  )
}

const search = () => {
  if (dialog.open) return
  dialog.showModal()
  input.select()
  void look()
}
for (const button of all('[data-search]')) button.addEventListener('click', search)
input.addEventListener('input', look)
dialog.addEventListener('click', (event) => {
  if (event.target === dialog || (event.target as Element).closest('a')) dialog.close()
})
dialog.addEventListener('keydown', (event) => {
  const links = all<HTMLElement>('.found a', dialog)
  const at = links.indexOf(document.activeElement as HTMLElement)
  if (event.key === 'Enter' && at < 0) links[0]?.click()
  if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return
  event.preventDefault()
  const next = at + (event.key === 'ArrowDown' ? 1 : -1)
  if (next < 0) input.focus()
  else links[Math.min(next, links.length - 1)]?.focus()
})
addEventListener('keydown', (event) => {
  if (event.key === 'Escape' && side.classList.contains('open')) menu(false)
  if ((event.ctrlKey || event.metaKey) && !event.altKey && !event.shiftKey && event.key === 'b' && !narrow.matches) {
    event.preventDefault()
    fold()
    return
  }
  if (event.ctrlKey || event.metaKey || event.altKey || (event.target as Element).closest('input, textarea, select')) return
  if (event.key !== '/') return
  event.preventDefault()
  search()
})

const depths = all<HTMLButtonElement>('[data-depth]')
const deep = all<HTMLDetailsElement>('.prose details')
function depth(all: boolean) {
  for (const button of depths) button.setAttribute('aria-pressed', String((button.dataset.depth === 'all') === all))
  for (const part of deep) part.open = all
}
for (const button of depths) {
  button.addEventListener('click', () => {
    localStorage.setItem('depth', button.dataset.depth!)
    depth(button.dataset.depth === 'all')
  })
}
if (depths.length && localStorage.getItem('depth') === 'all') depth(true)

const contents = all<HTMLAnchorElement>('.toc a')
if (contents.length) {
  const heads = contents.map((link) => document.getElementById(decodeURIComponent(link.hash.slice(1)))!)
  const mark = () => {
    const at = heads.findLastIndex((head) => head.getBoundingClientRect().top < 160)
    contents.forEach((link, ix) => link.toggleAttribute('data-here', ix === at))
  }
  addEventListener('scroll', mark, { passive: true })
  mark()
}

const seen = new IntersectionObserver(
  (views) => {
    for (const view of views) {
      if (!view.isIntersecting) continue
      seen.unobserve(view.target)
      unveil(view.target as HTMLElement)
    }
  },
  { threshold: 0.2 },
)

function unveil(frame: HTMLElement) {
  const veil = one<HTMLCanvasElement>('canvas.veil', frame)
  const pen = veil.getContext('2d')!
  const start = performance.now()
  const step = (now: number) => {
    const t = Math.min(1, (now - start) / 650)
    for (let y = 0; y < veil.height; y++) {
      for (let x = 0; x < veil.width; x++) if (chance(x, y) < t) pen.clearRect(x, y, 1, 1)
    }
    if (t < 1) requestAnimationFrame(step)
    else veil.remove()
  }
  requestAnimationFrame(step)
}

if (!still.matches) {
  for (const frame of all<HTMLElement>('[data-veil]')) {
    const box = frame.getBoundingClientRect()
    if (box.top < innerHeight) continue
    const cell = Math.min(48, Math.max(8, box.width / 24))
    const veil = document.createElement('canvas')
    veil.className = 'veil'
    veil.width = Math.ceil(box.width / cell)
    veil.height = Math.ceil(box.height / cell)
    const pen = veil.getContext('2d')!
    pen.fillStyle = getComputedStyle(frame).getPropertyValue('--veil') || getComputedStyle(root).getPropertyValue('--surface')
    pen.fillRect(0, 0, veil.width, veil.height)
    frame.append(veil)
    seen.observe(frame)
  }
}
