import { accent } from './palette'
import { chance } from './pixel'
import { still, waves, wearSlowly } from './site'

const NAME = 'Komado'
const UNIT = 68
const [WIDE, HIGH, BASE] = [218, 76, 72]
const APART = 3
const PARTS = [0, 68, 148, WIDE]
const BLOCK = 4
const FALL = 1.1
const TURN = 7
const STOPS = [
  [0.5],
  [0.22, 0.41, 0.52, 0.73, 0.9, 0.03],
  [0.3, 0.75],
]

const hero = document.querySelector<HTMLElement>('.hero')!
const word = hero.querySelector<HTMLElement>('.word')!
const shown = hero.querySelector<HTMLCanvasElement>('canvas')!
const pen = shown.getContext('2d')!
const cat = hero.querySelector<HTMLElement>('.cat')!
const film = hero.querySelector<HTMLVideoElement>('video')!
const buttons = [...hero.querySelectorAll<HTMLButtonElement>('.titles button')]
const pauser = hero.querySelector<HTMLButtonElement>('[data-pause]')!

const picture = (src: string) => Object.assign(new Image(), { src })
const pictures = [picture(film.poster), picture('/film/fight.webp'), picture('/film/duchess.webp')]
const places = STOPS.map((stops) => stops[0]!)
const falls = [0, 0.15, 0.3]

let letters: HTMLCanvasElement | undefined
let rim: HTMLCanvasElement | undefined
const scene = document.createElement('canvas')
const stage = scene.getContext('2d')!

let open = 0
let clock = 0
let since = 0
let playing = !still.matches
let touring = !localStorage.getItem('accent')
let inView = true
let dirty = true
let before = performance.now()

export const frame = (cat: HTMLElement, at: number) => (cat.style.backgroundPositionX = `${-128 * (Math.floor(at * 8) % 24)}px`)

function sheet(draw: (pen: CanvasRenderingContext2D) => void) {
  const canvas = document.createElement('canvas')
  canvas.width = WIDE
  canvas.height = HIGH
  draw(canvas.getContext('2d')!)
  return canvas
}

const thicker = (what: HTMLCanvasElement, by: number) =>
  sheet((pen) => {
    for (let y = -by; y <= by; y++) for (let x = -by; x <= by; x++) pen.drawImage(what, x, y)
  })

function write() {
  const plain = sheet((pen) => {
    pen.font = `${UNIT}px Jersey`
    let x = APART - 1
    for (const letter of NAME) {
      pen.fillText(letter, x, BASE)
      x += Math.round(pen.measureText(letter).width) + APART
    }
  })
  letters = thicker(plain, 1)
  rim = thicker(plain, 2)
}

function colorOf(source: CanvasImageSource) {
  const small = document.createElement('canvas')
  small.width = small.height = 48
  const pen = small.getContext('2d', { willReadFrequently: true })!
  pen.drawImage(source, 0, 0, 48, 48)
  return accent(pen.getImageData(0, 0, 48, 48).data)
}

async function show(at: number, keep: boolean) {
  open = at
  since = clock
  buttons.forEach((button, ix) => button.setAttribute('aria-pressed', String(ix === at)))
  await pictures[at]!.decode()
  if (open === at) wearSlowly(colorOf(pictures[at]!), keep)
}

function pause(stop: boolean) {
  playing = !stop
  pauser.setAttribute('aria-label', stop ? 'Play the pictures' : 'Pause the pictures')
  pauser.toggleAttribute('data-stopped', stop)
}

function compose(wide: number, high: number) {
  scene.width = wide
  scene.height = high
  const cell = wide / WIDE
  const top = (BASE - 42) * cell
  const tall = high - top
  pictures.forEach((poster, ix) => {
    const moves = ix === 0 && film.readyState > 1
    const [w, h] = moves ? [film.videoWidth, film.videoHeight] : [poster.naturalWidth, poster.naturalHeight]
    if (!w) return
    const [left, across] = [PARTS[ix]! * cell, (PARTS[ix + 1]! - PARTS[ix]!) * cell]
    const scale = Math.max(across / w, tall / h)
    const [sw, sh] = [across / scale, tall / scale]
    stage.drawImage(moves ? film : poster, (w - sw) / 2, (h - sh) * places[ix]!, sw, sh, left, top, across, tall)
  })
  stage.imageSmoothingEnabled = false
  stage.globalCompositeOperation = 'destination-in'
  stage.drawImage(letters!, 0, 0, wide, high)
  stage.globalCompositeOperation = 'destination-over'
  const paint = rim!.getContext('2d')!
  paint.globalCompositeOperation = 'source-in'
  paint.fillStyle = getComputedStyle(word).color
  paint.fillRect(0, 0, WIDE, HIGH)
  stage.drawImage(rim!, 0, 0, wide, high)
}

function draw() {
  if (!letters) return
  const wide = Math.round(word.clientWidth * Math.min(2, devicePixelRatio))
  const high = Math.round((wide * HIGH) / WIDE)
  compose(wide, high)
  if (shown.width !== wide) {
    shown.width = wide
    shown.height = high
  }
  pen.clearRect(0, 0, wide, high)
  const cell = wide / WIDE
  for (let part = 0; part < buttons.length; part++) {
    const [from, to] = [PARTS[part]!, PARTS[part + 1]!]
    const fallen = still.matches ? 9 : (clock - falls[part]!) / FALL
    if (fallen > 1.7) {
      const [left, right] = [Math.round(from * cell), Math.round(to * cell)]
      pen.drawImage(scene, left, 0, right - left, high, left, 0, right - left, high)
      continue
    }
    for (let y = 0; y < HIGH; y += BLOCK) {
      for (let x = from; x < to; x += BLOCK) {
        const late = (1 - y / HIGH) * 0.7 + chance(x, y) * 0.35
        const near = Math.min(1, (fallen * 1.6 - late) / 0.55)
        if (near <= 0) continue
        const far = (1 - near) ** 3
        const [left, top] = [Math.round(x * cell), Math.round(y * cell)]
        const [w, h] = [Math.round(Math.min(x + BLOCK, to) * cell) - left, Math.round((y + BLOCK) * cell) - top]
        pen.globalAlpha = 1 - far
        pen.drawImage(scene, left, top, w, h, left, top - far * high * 0.6, w, h)
      }
    }
    pen.globalAlpha = 1
  }
}

function tick() {
  const now = performance.now()
  const spent = Math.min(0.1, (now - before) / 1000)
  before = now
  const going = playing && inView && waves.awake
  if (going && film.paused) film.play().catch(() => pause(true))
  if (!going && !film.paused) film.pause()
  const falling = falls.some((start) => clock - start < FALL * 1.7)
  if (going || falling) clock += spent
  if (going) {
    if (touring && clock - since > TURN) void show((open + 1) % buttons.length, false)
    STOPS.forEach((stops, ix) => (places[ix]! += (stops[Math.floor(clock / 2.6) % stops.length]! - places[ix]!) * 0.14))
    frame(cat, now / 1000)
  }
  if (inView && (going || falling || dirty)) {
    dirty = false
    draw()
  }
}

buttons.forEach((button, ix) => {
  button.addEventListener('click', () => {
    touring = false
    falls[ix] = clock
    void show(ix, true)
  })
  button.addEventListener('pointerenter', ({ pointerType }) => {
    if (pointerType !== 'mouse') return
    touring = false
    if (ix !== open) void show(ix, false)
  })
})
pauser.addEventListener('click', () => {
  touring = false
  pause(playing)
})
const again = () => (dirty = true)
for (const one of pictures) one.addEventListener('load', again)
new IntersectionObserver(([view]) => (inView = view!.isIntersecting)).observe(word)
new ResizeObserver(again).observe(word)
new MutationObserver(again).observe(document.documentElement, { attributeFilter: ['style'] })
pause(!playing)
await document.fonts.load(`${UNIT}px Jersey`)
write()
clock = 0
setInterval(tick, 33)
