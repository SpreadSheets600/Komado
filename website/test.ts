import { expect, test } from 'bun:test'
import { Follower } from './src/pace'
import { contrast, palette } from './src/palette'
import { find } from './src/search'

test('everything can be read, whatever colour a cover gives', () => {
  for (let hue = 0; hue < 24; hue++) {
    for (const light of [false, true]) {
      const { accent, bg, surface, raised, text, muted, 'on-accent': on, 'wave-3': wave } = palette({ h: hue / 24, s: 0.8, l: 0.5 }, light)
      const pairs = [[text, bg], [muted, bg], [muted, wave], [muted, surface], [on, accent], [accent, bg], [text, raised]] as const
      for (const [a, b] of pairs) expect(contrast(a, b)).toBeGreaterThanOrEqual(4.45)
    }
  }
})

test('a player falls into step and stays', () => {
  const follower = new Follower()
  let position = 3
  for (let tick = 0; tick < 1200; tick++) {
    const now = tick / 20
    position = follower.steer(now + 10, position, now) ?? position
    position += (follower.speed * 1.002) / 20
    if (now > 20) expect(Math.abs(now + 10.05 - position)).toBeLessThan(0.05)
  }
})

test('titles are found as people remember them', () => {
  const known = [
    { names: ["Frieren: Beyond Journey's End", 'Sousou no Frieren'], about: 'Adventure' },
    { names: ['One Piece'], about: 'Adventure' },
    { names: ['Pokémon', 'ポケットモンスター'], about: 'Comedy' },
    { names: ['The Apothecary Diaries'], about: 'Mystery later' },
  ]
  const found = (asked: string) => find(known, asked).map(({ item }) => known.indexOf(item))
  expect(found('journey frieren')).toEqual([0])
  expect(found('frierne')).toEqual([0])
  expect(found('onepiece')).toEqual([1])
  expect(found('pokemon')).toEqual([2])
  expect(found('モンスター')).toEqual([2])
  expect(found('apotecary')).toEqual([3])
  expect(found('adventure')).toEqual([0, 1])
  expect(found('bleach')).toEqual([])
})
