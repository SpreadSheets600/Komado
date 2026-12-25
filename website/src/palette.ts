export type Hsl = { h: number; s: number; l: number }

export const ACCENTS: [name: string, h: number, s: number, l: number][] = [
  ['Vermilion', 0.028, 0.78, 0.58],
  ['Amber', 0.11, 0.85, 0.58],
  ['Moss', 0.28, 0.45, 0.55],
  ['Jade', 0.44, 0.55, 0.5],
  ['Azure', 0.57, 0.75, 0.6],
  ['Iris', 0.7, 0.7, 0.7],
  ['Plum', 0.88, 0.6, 0.65],
]

type Rgb = [number, number, number]

const clamp = (value: number, least: number, most: number) => Math.min(most, Math.max(least, value))

export function rgb({ h, s, l }: Hsl): Rgb {
  const channel = (n: number) => {
    const k = (n + h * 12) % 12
    return l - s * Math.min(l, 1 - l) * Math.max(-1, Math.min(k - 3, 9 - k, 1))
  }
  return [channel(0), channel(8), channel(4)]
}

function luminance(color: Rgb): number {
  const [r, g, b] = color.map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)) as Rgb
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}

export function contrast(a: Rgb, b: Rgb): number {
  const [low, high] = [luminance(a), luminance(b)].sort((x, y) => x - y) as [number, number]
  return (high + 0.05) / (low + 0.05)
}

const mix = (under: Rgb, over: Rgb, part: number) => under.map((v, i) => v + (over[i]! - v) * part) as Rgb

export function palette(seed: Hsl, light: boolean) {
  const { h } = seed
  const tint = clamp(seed.s / 0.35, 0, 1)
  const tone = (s: number, l: number): Hsl => ({ h, s: s * tint, l })
  const accent = light
    ? { h, s: Math.min(seed.s * 1.1, 0.8), l: clamp(seed.l, 0.3, 0.5) }
    : { h, s: Math.min(seed.s * 1.1, 0.86), l: clamp(seed.l, 0.55, 0.78) }
  if (light) while (luminance(rgb(accent)) > 0.15) accent.l -= 0.02
  else while (luminance(rgb(accent)) < 0.32 && accent.l < 0.9) accent.l += 0.02
  const tones = light
    ? {
        accent,
        'on-accent': { h, s: 0, l: 1 },
        bg: tone(0.3, 0.965),
        surface: tone(0.3, 0.99),
        raised: tone(0.22, 0.925),
        line: tone(0.2, 0.86),
        text: tone(0.2, 0.1),
        muted: tone(0.08, 0.36),
      }
    : {
        accent,
        'on-accent': tone(0.5, 0.07),
        bg: tone(0.09, 0.047),
        surface: tone(0.08, 0.078),
        raised: tone(0.07, 0.118),
        line: tone(0.07, 0.17),
        text: tone(0.1, 0.95),
        muted: tone(0.05, 0.66),
      }
  const over = (part: number) => mix(rgb(tones.bg), rgb(accent), part)
  let most = 0.18
  while (contrast(rgb(tones.muted), over(most)) < 4.5 && most > 0.02) most -= 0.01
  return {
    ...(Object.fromEntries(Object.entries(tones).map(([name, tone]) => [name, rgb(tone)])) as Record<
      keyof typeof tones,
      Rgb
    >),
    'wave-1': over(most / 3),
    'wave-2': over((most * 2) / 3),
    'wave-3': over(most),
  }
}

export const css = (color: Rgb) => `rgb(${color.map((v) => Math.round(v * 255)).join(' ')})`

export function variables(seed: Hsl, light: boolean): string {
  return Object.entries(palette(seed, light))
    .map(([name, color]) => `--${name}:${css(color)}`)
    .join(';')
}

export function accent(pixels: ArrayLike<number>): Hsl {
  const bins = Array.from({ length: 24 }, () => ({ weight: 0, turn: [0, 0], s: 0, l: 0 }))
  for (let at = 0; at < pixels.length; at += 4) {
    const [r, g, b] = [pixels[at]! / 255, pixels[at + 1]! / 255, pixels[at + 2]! / 255]
    const most = Math.max(r, g, b)
    const least = Math.min(r, g, b)
    const wide = most - least
    const l = (most + least) / 2
    if (wide === 0) continue
    const s = wide / (1 - Math.abs(2 * l - 1))
    const weight = s * (1 - Math.abs(2 * l - 1))
    if (weight < 0.08) continue
    const sixth = most === r ? ((g - b) / wide + 6) % 6 : most === g ? (b - r) / wide + 2 : (r - g) / wide + 4
    const h = sixth / 6
    const bin = bins[Math.min(23, Math.floor(h * 24))]!
    bin.weight += weight
    bin.turn[0]! += Math.cos(h * Math.PI * 2) * weight
    bin.turn[1]! += Math.sin(h * Math.PI * 2) * weight
    bin.s += s * weight
    bin.l += l * weight
  }
  const best = bins.reduce((a, b) => (b.weight > a.weight ? b : a))
  if (best.weight <= 4) return { h: 0, s: 0, l: 0.8 }
  const h = (Math.atan2(best.turn[1]!, best.turn[0]!) / (Math.PI * 2) + 1) % 1
  return { h, s: best.s / best.weight, l: best.l / best.weight }
}
