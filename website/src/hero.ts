import { accent } from './palette'
import { ORDER } from './pixel'
import { still, waves, wearSlowly } from './site'

const CELL = 6
const DEEP = 0.6
const STOPS = [0, 0.2, 0.39, 0.5, 0.71, 0.9]
const PAPER = '#fff3e2'

const hero = document.querySelector<HTMLElement>('.hero')!
const all = <T extends Element>(what: string) => [...hero.querySelectorAll<T>(what)]
const one = <T extends Element>(what: string) => hero.querySelector<T>(what)!

const panes = all<HTMLElement>('.pane').map((box) => ({
  box,
  media: box.querySelector<HTMLImageElement | HTMLVideoElement>('img, video')!,
  opens: box.querySelector<HTMLButtonElement>('.opens')!,
  bar: box.querySelector<HTMLElement>('.bar i')!,
}))
const pauses = all<HTMLButtonElement>('[data-pause]')
const film = one<HTMLVideoElement>('video')
const poster = new Image()
const strip = one<HTMLImageElement>('.strip img')
const text = one<HTMLElement>('.novel p')
const lines = all<HTMLElement>('.novel p span')
const floor = one<HTMLElement>('.floor')
const cat = one<HTMLElement>('.cat')
const mirror = one<HTMLCanvasElement>('canvas')
const glass = mirror.getContext('2d', { willReadFrequently: true })!
const lasts = [6.8, STOPS.length * 2.4, lines.length * 4]

let open = 0
let clock = 0
let playing = !still.matches
let touring = !localStorage.getItem('accent')
let settled = 0
let inView = true
let before = performance.now()

export const frame = (cat: HTMLElement, at: number) => (cat.style.backgroundPositionX = `${-128 * (Math.floor(at * 8) % 24)}px`)

function colorOf(source: CanvasImageSource) {
  const small = document.createElement('canvas')
  small.width = small.height = 48
  const pen = small.getContext('2d', { willReadFrequently: true })!
  pen.drawImage(source, 0, 0, 48, 48)
  return accent(pen.getImageData(0, 0, 48, 48).data)
}

async function show(at: number, keep: boolean) {
  if (at !== open) {
    open = at
    clock = 0
    film.currentTime = 0
    panes.forEach(({ box, opens }, ix) => {
      box.toggleAttribute('data-open', ix === at)
      opens.setAttribute('aria-pressed', String(ix === at))
    })
    settle()
  }
  const picture = new Image()
  picture.src = at === 0 ? film.poster : (panes[at]!.media as HTMLImageElement).src
  await picture.decode()
  if (open === at) wearSlowly(colorOf(picture), keep)
}

function settle() {
  settled = performance.now() + 700
  progress()
}

function pause(stop: boolean) {
  playing = !stop
  for (const button of pauses) {
    button.setAttribute('aria-label', stop ? 'Play' : 'Pause')
    button.toggleAttribute('data-stopped', stop)
  }
}

function progress() {
  const part = Math.min(1, clock / lasts[open]!)
  panes[open]!.bar.style.setProperty('--at', String(part))
  const stop = open === 1 ? STOPS[Math.min(STOPS.length - 1, Math.floor(part * STOPS.length))]! : 0
  const most = Math.max(0, strip.offsetHeight - panes[1]!.box.offsetHeight)
  strip.style.translate = `-50% ${-Math.min(most, stop * strip.offsetHeight)}px`
  const said = open === 2 ? Math.min(lines.length - 1, Math.floor(part * lines.length)) : -1
  lines.forEach((line, ix) => line.toggleAttribute('data-said', ix === said))
  const row = parseFloat(getComputedStyle(text).lineHeight)
  text.scrollTop = said < 1 ? 0 : Math.round(lines[said]!.offsetTop / row) * row
}

function reflect() {
  const ground = floor.getBoundingClientRect()
  const wide = Math.ceil(ground.width / CELL)
  const high = Math.ceil(ground.height / CELL)
  if (mirror.width !== wide || mirror.height !== high) {
    mirror.width = wide
    mirror.height = high
  }
  const lean = parseFloat(getComputedStyle(hero).getPropertyValue('--lean'))
  glass.clearRect(0, 0, wide, high)
  for (const { box, media } of panes) {
    const { left, right, top, bottom, height } = box.getBoundingClientRect()
    glass.save()
    glass.setTransform(1 / CELL, 0, 0, -DEEP / CELL, -ground.left / CELL, (ground.top * DEEP) / CELL)
    glass.beginPath()
    glass.moveTo(left, bottom)
    glass.lineTo(left + lean, top)
    glass.lineTo(right, top)
    glass.lineTo(right - lean, bottom)
    glass.clip()
    glass.fillStyle = PAPER
    glass.fillRect(left, top, right - left, height)
    const place = media.getBoundingClientRect()
    const scale = Math.max(place.width / +media.getAttribute('width')!, place.height / +media.getAttribute('height')!)
    const drawn = media !== film ? (media as HTMLImageElement) : film.videoWidth ? film : poster
    const [w, h] = drawn instanceof HTMLVideoElement ? [drawn.videoWidth, drawn.videoHeight] : [drawn.naturalWidth, drawn.naturalHeight]
    const [across, down] = [place.width / scale, place.height / scale]
    if (w) glass.drawImage(drawn, (w - across) / 2, (h - down) / 2, across, down, place.left, place.top, place.width, place.height)
    glass.restore()
  }
  const image = glass.getImageData(0, 0, wide, high)
  const from = new Uint32Array(image.data.buffer.slice(0))
  const to = new Uint32Array(image.data.buffer)
  const time = performance.now() / 900
  for (let y = 0; y < high; y++) {
    const shift = Math.round(Math.sin(y * 0.9 + time) * (y / high) * 2.4)
    const strength = 0.95 * (1 - y / high)
    for (let x = 0; x < wide; x++) {
      const lit = strength > ORDER[y & 7]![x & 7]!
      to[y * wide + x] = lit ? from[y * wide + Math.max(0, Math.min(wide - 1, x + shift))]! : 0
    }
  }
  glass.putImageData(image, 0, 0)
}

function tick() {
  const now = performance.now()
  const spent = Math.min(0.2, (now - before) / 1000)
  before = now
  const going = playing && inView && waves.awake
  const rolls = going && open === 0
  if (rolls && film.paused) film.play().catch(() => pause(true))
  if (!rolls && !film.paused) film.pause()
  if (going) {
    clock = open === 0 ? film.currentTime : clock + spent
    if (clock >= lasts[open]! - 0.15) {
      if (touring) void show((open + 1) % panes.length, false)
      else clock = 0
    }
    progress()
    frame(cat, now / 1000)
  }
  if (inView && (going || now < settled)) reflect()
}

panes.forEach(({ box, opens }, ix) => {
  opens.addEventListener('click', () => {
    touring = false
    void show(ix, true)
  })
  box.addEventListener('pointerenter', ({ pointerType }) => {
    if (pointerType !== 'mouse') return
    touring = false
    if (ix !== open) void show(ix, false)
  })
})
for (const button of pauses) {
  button.addEventListener('click', () => {
    touring = false
    pause(playing)
  })
}
for (const swatch of document.querySelectorAll('[data-accent]')) swatch.addEventListener('click', () => (touring = false))
new IntersectionObserver(([view]) => (inView = view!.isIntersecting)).observe(hero)
new ResizeObserver(settle).observe(hero)
for (const media of [poster, ...panes.map((pane) => pane.media)]) media.addEventListener('load', settle)
poster.src = film.poster
pause(!playing)
settle()
setInterval(tick, 66)
