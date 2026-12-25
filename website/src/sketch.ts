import { chance } from './pixel'

type Point = [number, number]
type Shape = { outline: Point[]; draw: () => string; label: string; middle: Point }

const SHAPE = /^(box|oval|choice|drum)(\*?) (\S+) (\d+) (\d+) (\d+) (\d+) (.+)$/
const FRAME = /^frame (\d+) (\d+) (\d+) (\d+) (.+)$/
const NOTE = /^text (\d+) (\d+) (.+)$/
const ARROW = /^(\S+) (<?>) (\S+?)(?: (-?\d+))?(?: : (.+))?$/

const safe = (value: string) => value.replace(/[&<>"]/g, (sign) => `&#${sign.charCodeAt(0)};`)
const between = ([ax, ay]: Point, [bx, by]: Point, part: number): Point => [ax + (bx - ax) * part, ay + (by - ay) * part]
const apart = ([ax, ay]: Point, [bx, by]: Point) => Math.hypot(bx - ax, by - ay)
const ring = (x: number, y: number, rx: number, ry: number, from = 0, to = 2, steps = 14): Point[] =>
  Array.from({ length: steps + 1 }, (_, at) => {
    const turn = Math.PI * (from + ((to - from) * at) / steps)
    return [x + rx * Math.cos(turn), y + ry * Math.sin(turn)]
  })

function crossing([px, py]: Point, [dx, dy]: Point, [ax, ay]: Point, [bx, by]: Point): number | undefined {
  const [ex, ey] = [bx - ax, by - ay]
  const across = dx * ey - dy * ex
  if (Math.abs(across) < 1e-9) return
  const along = ((px - ax) * dy - (py - ay) * dx) / -across
  if (along < 0 || along >= 1) return
  return ((ax - px) * ey - (ay - py) * ex) / across
}

const crossings = (from: Point, way: Point, outline: Point[]) =>
  outline
    .map((corner, at) => crossing(from, way, corner, outline[(at + 1) % outline.length]!))
    .filter((far) => far !== undefined)
    .sort((a, b) => a - b)

function edge(shape: Shape, toward: Point): Point {
  const far = apart(shape.middle, toward)
  const way: Point = [(toward[0] - shape.middle[0]) / far, (toward[1] - shape.middle[1]) / far]
  const out = crossings(shape.middle, way, shape.outline).at(-1)! + 7
  return [shape.middle[0] + way[0] * out, shape.middle[1] + way[1] * out]
}

function words(label: string, [x, y]: Point, kind: string, big = 21, small = 16): string {
  const lines = label.split('|').map((line) => line.trim())
  const sizes = lines.map((_, at) => (at ? small : big))
  let top = y - (sizes.reduce((sum, size) => sum + size, 0) * 1.25) / 2
  return lines
    .map((line, at) => {
      const size = sizes[at]!
      top += size * 1.25
      return `<text class="${at ? `${kind} less` : kind}" x="${x}" y="${(top - size * 0.35).toFixed(1)}" font-size="${size}">${safe(line)}</text>`
    })
    .join('')
}

export function sketch(rows: string[]): string {
  const seed = [...rows.join()].reduce((sum, letter) => Math.imul(sum, 31) + letter.charCodeAt(0), 7)
  let drawn = 0
  const off = (by: number) => (chance(drawn++, seed) - 0.5) * 2 * by
  const at = ([x, y]: Point, by = 1.3) => `${(x + off(by)).toFixed(1)} ${(y + off(by)).toFixed(1)}`
  const path = (d: string, kind = '') => `<path${kind && ` class="${kind}"`} d="${d}"/>`
  const twice = (stroke: () => string, kind = '') => path(stroke() + stroke(), kind)

  const line = (a: Point, b: Point) => `M${at(a)}Q${at(between(a, b, 0.5), Math.min(3, apart(a, b) / 50))} ${at(b)}`
  const curve = (points: Point[]) => {
    const middle = points.slice(1, -1).map((point, ix) => `Q${at(point)} ${at(between(point, points[ix + 2]!, ix === points.length - 3 ? 1 : 0.5), 0.6)}`)
    return `M${at(points[0]!)}${middle.join('')}`
  }
  const rounded = (corners: Point[]) => {
    const parts = corners.map((corner, ix) => {
      const next = corners[(ix + 1) % corners.length]!
      const cut = Math.min(12, apart(corner, next) / 4) / apart(corner, next)
      const after = corners[(ix + 2) % corners.length]!
      const turn = Math.min(12, apart(next, after) / 4) / apart(next, after)
      const [start, end] = [between(corner, next, cut), between(corner, next, 1 - cut)]
      return `${ix ? '' : `M${at(start)}`}Q${at(between(start, end, 0.5), 1.8)} ${at(end)}Q${at(next, 0.6)} ${at(between(next, after, turn))}`
    })
    return parts.join('')
  }
  const hatch = (outline: Point[]) => {
    const way: Point = [Math.SQRT1_2, -Math.SQRT1_2]
    const depth = ([x, y]: Point) => (x + y) * Math.SQRT1_2
    const depths = outline.map(depth)
    const strokes: string[] = []
    for (let far = Math.min(...depths) + 6; far < Math.max(...depths); far += 9) {
      const from: Point = [far * Math.SQRT1_2, far * Math.SQRT1_2]
      const [first, last] = crossings(from, way, outline)
      if (first === undefined || last === undefined || last - first < 10) continue
      const point = (along: number): Point => [from[0] + way[0] * along, from[1] + way[1] * along]
      strokes.push(line(point(first + 3), point(last - 3)))
    }
    return path(strokes.join(''), 'hatch')
  }

  const shapes = new Map<string, Shape>()
  const frames: string[] = []
  const notes: string[] = []
  const arrows: RegExpMatchArray[] = []
  let size: Point | undefined
  let says = ''

  for (const row of rows) {
    const [word, rest] = [row.slice(0, row.indexOf(' ')), row.slice(row.indexOf(' ') + 1)]
    const shape = row.match(SHAPE)
    const frame = row.match(FRAME)
    const note = row.match(NOTE)
    const arrow = row.match(ARROW)
    if (word === 'size') size = rest.split(' ').map(Number) as Point
    else if (word === 'says') says = rest
    else if (frame) {
      const [x, y, w, h] = frame.slice(1, 5).map(Number) as [number, number, number, number]
      frames.push(path(rounded([[x, y], [x + w, y], [x + w, y + h], [x, y + h]]), 'frame'), words(frame[5]!, [x + 4, y - 14], 'start', 18))
    } else if (note) notes.push(words(note[3]!, [+note[1]!, +note[2]!], 'note', 17, 17))
    else if (shape) {
      const [, kind, marked, id, , , , , label] = shape
      const [x, y, w, h] = shape.slice(4, 8).map(Number) as [number, number, number, number]
      const middle: Point = [x + w / 2, y + h / 2]
      const cap = 11
      const outline: Point[] = {
        box: [[x, y], [x + w, y], [x + w, y + h], [x, y + h]] as Point[],
        choice: [[x + w / 2, y], [x + w, y + h / 2], [x + w / 2, y + h], [x, y + h / 2]] as Point[],
        oval: ring(middle[0], middle[1], w / 2, h / 2).slice(1),
        drum: [...ring(middle[0], y + cap, w / 2, cap, 1, 2), ...ring(middle[0], y + h - cap, w / 2, cap, 0, 1)],
      }[kind as 'box' | 'choice' | 'oval' | 'drum']
      const stroke = {
        box: () => rounded(outline),
        choice: () => rounded(outline),
        oval: () => curve(ring(middle[0], middle[1], w / 2 + 1, h / 2 + 1, off(0.2), 2.1)),
        drum: () =>
          curve(ring(middle[0], y + cap, w / 2, cap, 0, 2.05)) +
          line([x, y + cap], [x, y + h - cap]) +
          line([x + w, y + cap], [x + w, y + h - cap]) +
          curve(ring(middle[0], y + h - cap, w / 2, cap, 0, 1)),
      }[kind as 'box' | 'choice' | 'oval' | 'drum']
      const ground = path(`M${outline.map(([px, py]) => `${px.toFixed(1)} ${py.toFixed(1)}`).join('L')}Z`, 'fill')
      shapes.set(id!, { outline, middle, label: label!, draw: () => ground + (marked ? hatch(outline) : '') + twice(stroke) + words(label!, [middle[0], middle[1] + (kind === 'drum' ? cap * 0.8 : 0)], '') })
    } else if (arrow) arrows.push(arrow)
    else throw new Error(`This is not a line of a sketch: ${row}`)
  }
  if (!size || !says) throw new Error('A sketch needs a size, and what it says for those who do not see it')

  const labels: string[] = []
  const ways = arrows.map(([row, from, sort, to, bend, label]) => {
    const [a, b] = [shapes.get(from!), shapes.get(to!)]
    if (!a || !b) throw new Error(`Nothing in the sketch has this name: ${row}`)
    const half = between(a.middle, b.middle, 0.5)
    const far = apart(a.middle, b.middle)
    const by = Number(bend ?? 0) * 2
    const pull: Point = [half[0] - ((b.middle[1] - a.middle[1]) / far) * by, half[1] + ((b.middle[0] - a.middle[0]) / far) * by]
    const [start, end] = [edge(a, by ? pull : b.middle), edge(b, by ? pull : a.middle)]
    const turn: Point = by ? pull : between(start, end, 0.5)
    if (label) {
      const place = between(between(start, turn, 0.5), between(turn, end, 0.5), 0.5)
      const wide = label.length * 8.6 + 10
      labels.push(`<rect x="${place[0] - wide / 2}" y="${place[1] - 12}" width="${wide}" height="24"/>`, words(label, place, 'note', 17))
    }
    const head = (tip: Point) => {
      const back = Math.atan2(turn[1] - tip[1], turn[0] - tip[0])
      return [-0.42, 0.42].map((open) => line(tip, [tip[0] + 14 * Math.cos(back + open), tip[1] + 14 * Math.sin(back + open)])).join('')
    }
    return twice(() => `M${at(start)}Q${at(turn, 2)} ${at(end, 0.6)}`) + path(head(end) + (sort === '<>' ? head(start) : ''))
  })

  const [wide, high] = size
  return `<figure class="sketch" tabindex="0"><svg viewBox="0 0 ${wide} ${high}" role="img" aria-label="${safe(says)}">${[...frames, ...ways, ...[...shapes.values()].map((shape) => shape.draw()), ...labels, ...notes].join('')}</svg></figure>`
}
