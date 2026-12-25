import { frame } from './hero'
import { Follower } from './pace'
import { find } from './search'
import { still, waves } from './site'

const all = <T extends Element>(what: string, within: ParentNode = document) => [...within.querySelectorAll<T>(what)]
const one = <T extends Element>(what: string, within: ParentNode = document) => within.querySelector<T>(what)!
const press = (buttons: Element[], on: Element | null) => {
  for (const button of buttons) button.setAttribute('aria-pressed', String(button === on))
}

const agent = navigator.userAgent
const os = /Android/.test(agent) ? 'android' : /Windows/.test(agent) ? 'windows' : /iPhone|iPad/.test(agent) ? null : /Mac/.test(agent) ? 'macos' : /Linux/.test(agent) ? 'linux' : null
if (os) {
  const file = one<HTMLAnchorElement>(`[data-os=${os}]`)
  file.classList.add('yours')
  one('[data-own] span').textContent = `Get Komado for ${one('b', file).textContent}`
}

const RATE = 1.012
const guest = { at: 10, follower: new Follower() }
const cats = Object.fromEntries(all<HTMLElement>('[data-cat]').map((cat) => [cat.dataset.cat!, cat]))
const times = Object.fromEntries(all<HTMLElement>('[data-time]').map((time) => [time.dataset.time!, time]))
const gap = one<HTMLElement>('[data-gap]')
const does = one<HTMLElement>('[data-does]')
const chart = one<HTMLCanvasElement>('.gap canvas')
const ink = chart.getContext('2d')!
const run = one<HTMLButtonElement>('[data-run]')
const past: number[] = Array(chart.width / 3).fill(0)
let clock = 0
let host = 10
let running = !still.matches
let before = 0
let near = false

const stamp = (seconds: number) => `${Math.floor(seconds / 60)}:${(seconds % 60).toFixed(2).padStart(5, '0')}`

function showParty() {
  const off = guest.at - host
  frame(cats.host!, host)
  frame(cats.guest!, guest.at)
  times.host!.textContent = stamp(host)
  times.guest!.textContent = stamp(guest.at)
  gap.textContent = `${Math.abs(off).toFixed(2)} s`
  const { speed, sought } = guest.follower
  does.textContent = Math.abs(off) > 1 ? 'Too far, about to jump' : clock - sought < 1 ? 'Jumped' : Math.abs(speed - 1) < 0.0001 ? 'In step' : `Playing at ${(speed * 100).toFixed(1)}% to ${off > 0 ? 'wait' : 'catch up'}`
}

function plot() {
  const styles = getComputedStyle(document.documentElement)
  ink.clearRect(0, 0, chart.width, chart.height)
  ink.fillStyle = styles.getPropertyValue('--line')
  ink.fillRect(0, 10, chart.width, 1)
  ink.fillStyle = styles.getPropertyValue('--accent')
  past.forEach((off, x) => {
    const high = Math.round(Math.sign(off) * Math.min(10, Math.sqrt(Math.abs(off)) * 9))
    ink.fillRect(x * 3, high > 0 ? 10 - high : 10, 2, Math.max(1, Math.abs(high)))
  })
}

let plotted = 0
function play(now: number) {
  if (!running || !near) return
  const spent = Math.min(0.1, (now - before) / 1000)
  before = now
  clock += spent
  host += spent
  guest.at = guest.follower.steer(host, guest.at, clock) ?? guest.at
  guest.at += spent * guest.follower.speed * RATE
  if (clock - plotted > 0.12) {
    plotted = clock
    past.push(guest.at - host)
    past.shift()
    plot()
  }
  showParty()
  requestAnimationFrame(play)
}
function go(on: boolean) {
  running = on
  run.setAttribute('aria-pressed', String(on))
  one('span', run).textContent = on ? 'Pause' : 'Play'
  before = performance.now()
  if (on) requestAnimationFrame(play)
}
run.addEventListener('click', () => go(!running))
for (const button of all<HTMLElement>('[data-push]')) {
  button.addEventListener('click', () => {
    guest.at += Number(button.dataset.push)
    guest.follower = new Follower()
    guest.follower.sought = clock - 1.5
    if (!running) go(true)
  })
}
new IntersectionObserver(([view]) => {
  const was = near
  near = view!.isIntersecting
  if (near && !was && running) go(true)
}).observe(one('.stage'))
one('span', run).textContent = running ? 'Pause' : 'Play'
showParty()
plot()

const lines = all<HTMLElement>('[data-line]')
const reader = one<HTMLButtonElement>('[data-read]')
let voice = 0
function speak(at: number) {
  clearTimeout(voice)
  lines.forEach((line, ix) => line.toggleAttribute('data-said', ix === at))
  const on = at >= 0 && at < lines.length
  reader.setAttribute('aria-pressed', String(on))
  one('span', reader).textContent = on ? 'Stop' : 'Follow the voice'
  if (on) voice = window.setTimeout(() => speak(at + 1), 500 + lines[at]!.textContent!.length * 58)
}
reader.addEventListener('click', () => speak(reader.getAttribute('aria-pressed') === 'true' ? -1 : 0))
lines.forEach((line, ix) => line.addEventListener('click', () => speak(ix)))

const LIBRARY = [
  { names: ["Frieren: Beyond Journey's End", 'Sousou no Frieren'], about: 'Adventure Drama Fantasy', kind: 'Anime' },
  { names: ['The Apothecary Diaries', 'Kusuriya no Hitorigoto'], about: 'Drama Mystery', kind: 'Novel' },
  { names: ['One Piece'], about: 'Action Adventure Comedy', kind: 'Manga' },
  { names: ['Pokémon', 'ポケットモンスター'], about: 'Adventure Comedy', kind: 'Anime' },
  { names: ['The Count of Monte Cristo', 'Le Comte de Monte-Cristo'], about: 'Adventure Drama Alexandre Dumas', kind: 'Novel' },
  { names: ["Alice's Adventures in Wonderland"], about: 'Fantasy Lewis Carroll', kind: 'Novel' },
  { names: ['Pepper & Carrot'], about: 'Comedy Fantasy David Revoy', kind: 'Manga' },
  { names: ['Sintel'], about: 'Action Fantasy Blender', kind: 'Anime' },
  { names: ['Fullmetal Alchemist', 'Hagane no Renkinjutsushi'], about: 'Action Adventure Drama', kind: 'Manga' },
  { names: ['Journey to the West', 'Xi You Ji'], about: 'Adventure Fantasy', kind: 'Novel' },
]
const field = one<HTMLInputElement>('.shelf input')
const hits = one<HTMLElement>('.hits')
const line = (tag: string, text: string) => Object.assign(document.createElement(tag), { textContent: text })
const shelved = LIBRARY.map((item) => {
  const row = document.createElement('li')
  const about = line('span', item.kind)
  row.className = 'block'
  row.append(line('b', item.names[0]!), about)
  hits.append(row)
  return { item, row, about }
})
function lookUp() {
  const found = find(LIBRARY, field.value)
  for (const { item, row, about } of shelved) {
    const hit = found.find((one) => one.item === item)
    row.toggleAttribute('data-now', Boolean(hit))
    about.textContent = hit ? `${hit.guessed ? 'A slip, forgiven. ' : ''}Score ${hit.score}` : item.kind
  }
  one('.count').textContent = !field.value.trim()
    ? 'Ten titles'
    : found.length
      ? `Found ${found.length === 1 ? found[0]!.item.names[0] : `${found.length} titles`}`
      : 'Not in this library, also not with two slips'
}
field.addEventListener('input', lookUp)
for (const word of all<HTMLElement>('.try')) {
  word.addEventListener('click', () => {
    field.value = word.textContent!
    lookUp()
  })
}
lookUp()

const TASKS: Record<string, [part: string, does: string][]> = {
  watch: [
    ['window', 'You press an episode. The window only notes it and goes on drawing.'],
    ['core', 'A worker thread looks whether the episode was made ready while you watched the last one, or is downloaded.'],
    ['host', 'If not, one line of text goes to the extension host: which source, which episode.'],
    ['source', 'The extension asks its site for the servers and their videos, the way it was written to.'],
    ['core', 'Komado sorts the answers by the language, server and quality you like, and picks one.'],
    ['mpv', 'The player opens the address and decodes on the graphics card if it can.'],
    ['window', 'Each picture becomes part of the next frame, with the controls on top.'],
    ['store', 'Every few seconds the place is written down, so the cat can ask: where were we?'],
  ],
  cover: [
    ['window', 'A cover comes near the edge of the screen. Its place shows a plain colour first.'],
    ['art', 'Is it in memory? On the disk, under the hash of its address? Then nobody is asked.'],
    ['source', 'Otherwise it is fetched, at most 48 MB, into a file that only gets its name when it is whole.'],
    ['art', 'It is made as small as it will be shown. 48 by 48 dots of it vote for a colour.'],
    ['window', 'It arrives from behind squares. Open the title, and the app takes that colour.'],
    ['art', 'When covers fill 48 MB, those not seen for longest are let go.'],
  ],
  join: [
    ['window', 'You type 7KQ2-M9XT. Letters that look like numbers are read as numbers.'],
    ['party', 'The code goes through Argon2id, slowly on purpose. Out come an address and a password.'],
    ['friend', 'QUIC finds a way to the friend, straight through both routers if it can, and encrypted either way.'],
    ['party', 'Ten quick questions tell how far apart the two clocks are.'],
    ['friend', 'The host says what plays, where it is and since when. The video itself comes from them too.'],
    ['mpv', 'Your player starts at the right moment, and is nudged until it fits.'],
  ],
}
const tour = one<HTMLElement>('.tour')
const parts = all<HTMLElement>('[data-part]')
const tasks = all<HTMLButtonElement>('[data-task]')
let walk = 0
function point(steps: HTMLElement[], at: number) {
  steps.forEach((step, ix) => step.toggleAttribute('data-now', ix === at))
  for (const part of parts) part.toggleAttribute('data-now', part.dataset.part === steps[at]?.dataset.at)
}
function follow(task: string, moves: boolean) {
  clearTimeout(walk)
  const names = new Map(parts.map((part) => [part.dataset.part!, one('b', part).textContent!]))
  const steps = TASKS[task]!.map(([part, does]) => {
    const step = document.createElement('li')
    step.dataset.at = part
    const button = document.createElement('button')
    button.type = 'button'
    button.append(line('b', names.get(part)!), line('span', does))
    step.append(button)
    return step
  })
  steps.forEach((step, ix) =>
    step.addEventListener('click', () => {
      clearTimeout(walk)
      point(steps, ix)
    }),
  )
  tour.replaceChildren(...steps)
  const next = (at: number) => {
    point(steps, at)
    if (moves && at + 1 < steps.length) walk = window.setTimeout(() => next(at + 1), 1700)
  }
  next(0)
}
for (const task of tasks) {
  task.addEventListener('click', () => {
    press(tasks, task)
    follow(task.dataset.task!, !still.matches)
  })
}
follow('watch', false)
new IntersectionObserver(
  ([view], watching) => {
    if (!view!.isIntersecting) return
    watching.disconnect()
    if (!still.matches && !tour.contains(document.activeElement)) follow(tasks.find((task) => task.getAttribute('aria-pressed') === 'true')!.dataset.task!, true)
  },
  { threshold: 0.4 },
).observe(one('.map'))

const knobs = all<HTMLInputElement>('[data-knob]')
function turn() {
  const [cell, shades, grain] = knobs as [HTMLInputElement, HTMLInputElement, HTMLInputElement]
  waves.look = { cell: cell.valueAsNumber, shades: shades.valueAsNumber, grain: grain.checked }
  one('output', cell.parentElement!).textContent = `${cell.value} px`
  one('output', shades.parentElement!).textContent = shades.value
  waves.draw()
}
for (const knob of knobs) knob.addEventListener('input', turn)
one('[data-knobs]').addEventListener('click', () => {
  for (const knob of knobs) knob.type === 'range' ? (knob.value = '3') : (knob.checked = true)
  turn()
})

if (!still.matches) {
  const cat = one<HTMLElement>('[data-idle]')
  let seen = false
  new IntersectionObserver(([view]) => (seen = view!.isIntersecting)).observe(cat)
  setInterval(() => seen && !document.hidden && frame(cat, performance.now() / 1000), 125)
}

