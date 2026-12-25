export function chance(x: number, y: number): number {
  let n = Math.imul(x, 0x9e3779b1) ^ Math.imul(y, 0x85ebca77)
  n = Math.imul(n ^ (n >>> 15), 0x2c1b3c6d)
  n = Math.imul(n ^ (n >>> 12), 0x297a2d39)
  return ((n ^ (n >>> 15)) >>> 8) / 2 ** 24
}

export const ORDER: number[][] = Array.from({ length: 8 }, (_, y) =>
  Array.from({ length: 8 }, (_, x) => {
    let at = 0
    for (let bit = 0; bit < 3; bit++) {
      const a = (x >> bit) & 1
      const b = (y >> bit) & 1
      at |= (((a ^ b) << 1) | b) << (2 * (2 - bit))
    }
    return (at + 0.5) / 64
  }),
)

export function leaning(steps: number, across: number): string {
  const right: string[] = []
  const left: string[] = []
  for (let row = 0; row < steps; row++) {
    const over = Math.round(across * (1 - row / (steps - 1)))
    const [top, bottom] = [row, row + 1].map((edge) => `${+((edge / steps) * 100).toFixed(3)}%`)
    right.push(`calc(100% - ${across - over}px) ${top}`, `calc(100% - ${across - over}px) ${bottom}`)
    left.unshift(`${over}px ${bottom}`, `${over}px ${top}`)
  }
  return `polygon(${[...right, ...left].join(', ')})`
}
