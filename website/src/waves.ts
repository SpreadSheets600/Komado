import { chance, ORDER } from './pixel'

const CELL = 3
const COARSE = 4
const REACH = 190
const DENT = 0.9
const REST = 30_000
const D = Math.SQRT1_2
const AROUND = [1, 0, D, D, 0, 1, -D, D, -1, 0, -D, -D, 0, -1, D, -D]

const ease = (t: number) => t * t * t * (t * (t * 6 - 15) + 10)

function corner(left: number, top: number, across: number, down: number): number {
  const way = (Math.floor(chance(left, top) * 8) & 7) * 2
  return AROUND[way]! * across + AROUND[way + 1]! * down
}

function noise(x: number, y: number): number {
  const left = Math.floor(x)
  const top = Math.floor(y)
  const across = x - left
  const down = y - top
  const u = ease(across)
  const a = corner(left, top, across, down)
  const b = corner(left + 1, top, across - 1, down)
  const c = corner(left, top + 1, across, down - 1)
  const d = corner(left + 1, top + 1, across - 1, down - 1)
  const above = a + (b - a) * u
  return (above + (c + (d - c) * u - above) * ease(down)) * 1.5
}

export function folds(x: number, y: number): number {
  return Math.abs(noise(x, y)) + Math.abs(noise(x * 3, y * 3)) * 0.3 + Math.abs(noise(x * 9, y * 9)) * 0.09
}

export function height(x: number, y: number, time: number): number {
  const t = time * 0.02
  const push = folds(x - t, y - t * 0.6)
  return (folds(x + push, y + push) - 0.12) / 0.42
}

export type Look = { cell: number; shades: number; grain: boolean }
type Dent = { x: number; y: number; at: number }

export class Waves {
  look: Look = { cell: CELL, shades: 3, grain: true }
  private readonly pen: CanvasRenderingContext2D
  private dents: Dent[] = []
  private time = 40
  private touched = performance.now()
  private colors: number[] = []
  private timer = 0

  constructor(
    private readonly canvas: HTMLCanvasElement,
    private readonly still: MediaQueryList,
  ) {
    this.pen = canvas.getContext('2d')!
    addEventListener('resize', () => this.draw())
    addEventListener('scroll', () => this.wake(), { passive: true })
    addEventListener('keydown', () => this.wake())
    document.addEventListener('visibilitychange', () => this.wake())
    still.addEventListener('change', () => this.wake())
    addEventListener('pointermove', (event) => this.dent(event), { passive: true })
    this.recolor()
    this.wake()
  }

  recolor() {
    const styles = getComputedStyle(document.documentElement)
    this.colors = [1, 2, 3].map((shade) => {
      const [r, g, b] = styles.getPropertyValue(`--wave-${shade}`).match(/\d+/g)!.map(Number) as [number, number, number]
      return (255 << 24) | (b << 16) | (g << 8) | r
    })
    this.draw()
  }

  private dent(event: PointerEvent) {
    if (this.still.matches || event.pointerType === 'touch') return
    const last = this.dents.at(-1)
    if (last && Math.hypot(last.x - event.clientX, last.y - event.clientY) < 14) return
    this.dents = [...this.dents.slice(-15), { x: event.clientX, y: event.clientY, at: performance.now() }]
    this.wake()
  }

  private wake() {
    this.touched = performance.now()
    clearTimeout(this.timer)
    this.tick()
  }

  get awake() {
    return !document.hidden && !this.still.matches && performance.now() - this.touched <= REST
  }

  private tick() {
    const now = performance.now()
    const asleep = !this.awake
    this.dents = this.dents.filter((dent) => now - dent.at < DENT * 1000)
    const wait = this.dents.length ? 45 : 200
    if (now - this.drawn >= wait - 5) {
      if (!asleep) this.time += Math.min(0.2, (now - this.drawn) / 1000)
      this.draw()
    }
    if (!asleep) this.timer = window.setTimeout(() => this.tick(), wait)
  }

  private drawn = 0

  draw() {
    const { cell, shades, grain } = this.look
    const now = (this.drawn = performance.now())
    const wide = Math.ceil(innerWidth / cell)
    const high = Math.ceil(innerHeight / cell)
    if (this.canvas.width !== wide || this.canvas.height !== high) {
      this.canvas.width = wide
      this.canvas.height = high
      this.canvas.style.width = `${wide * cell}px`
      this.canvas.style.height = `${high * cell}px`
    }
    const columns = Math.ceil(wide / COARSE) + 2
    const rows = Math.ceil(high / COARSE) + 2
    const heights = new Float32Array(columns * rows)
    const span = Math.max(wide * cell, 720) / cell
    for (let y = 0; y < rows; y++) {
      for (let x = 0; x < columns; x++) {
        let deepest = 0
        for (const dent of this.dents) {
          const near = 1 - Math.hypot(x * COARSE * cell - dent.x, y * COARSE * cell - dent.y) / REACH
          if (near <= 0) continue
          deepest = Math.max(deepest, near * near * (3 - 2 * near) * (1 - (now - dent.at) / (DENT * 1000)))
        }
        heights[y * columns + x] = height((x * COARSE) / span, (y * COARSE) / span, this.time) - deepest * 0.7
      }
    }
    const image = this.pen.createImageData(wide, high)
    const pixels = new Uint32Array(image.data.buffer)
    for (let y = 0; y < high; y++) {
      const row = Math.floor(y / COARSE) * columns
      const down = (y % COARSE) / COARSE
      const order = ORDER[y & 7]!
      for (let x = 0; x < wide; x++) {
        const at = row + Math.floor(x / COARSE)
        const across = (x % COARSE) / COARSE
        const above = heights[at]! + (heights[at + 1]! - heights[at]!) * across
        const below = heights[at + columns]! + (heights[at + columns + 1]! - heights[at + columns]!) * across
        const value = (above + (below - above) * down) * shades + (grain ? order[x & 7]! : 0.5)
        const shade = Math.min(shades, Math.floor(value))
        if (shade > 0) pixels[y * wide + x] = this.colors[Math.ceil((shade * 3) / shades) - 1]!
      }
    }
    this.pen.putImageData(image, 0, 0)
  }
}
