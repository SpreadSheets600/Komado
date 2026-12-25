export type Named = { names: string[]; about: string }

export const fold = (text: string) =>
  text
    .normalize('NFD')
    .replace(/\p{M}/gu, '')
    .toLowerCase()

export const split = (text: string) => fold(text).split(/[^\p{L}\p{N}]+/u).filter(Boolean)

export function slips(a: string, b: string): number {
  const rows = [Array.from({ length: b.length + 1 }, (_, i) => i)]
  for (let i = 1; i <= a.length; i++) {
    const row = [i]
    for (let j = 1; j <= b.length; j++) {
      let least = Math.min(rows[i - 1]![j - 1]! + Number(a[i - 1] !== b[j - 1]), rows[i - 1]![j]! + 1, row[j - 1]! + 1)
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) least = Math.min(least, rows[i - 2]![j - 2]! + 1)
      row.push(least)
    }
    rows.push(row)
  }
  return rows[a.length]![b.length]!
}

function isSlip(asked: string, word: string): boolean {
  if (asked.length < 4) return false
  const allowed = asked.length < 8 ? 1 : 2
  return slips(asked, word) <= allowed || slips(asked, word.slice(0, asked.length)) <= allowed
}

function fit({ names, about }: Named, asked: string[], forgiving: boolean): number {
  const whole = asked.join('')
  const words = names.map(split)
  const rest = split(about)
  const byWhole = words.map((name) => {
    const joined = name.join('')
    const at = joined.indexOf(whole)
    return at < 0 ? 0 : at > 0 ? 20 : joined.length === whole.length ? 100 : 60
  })
  const byWord = asked.map((one) =>
    Math.max(
      0,
      ...words.flat().map((word) => {
        const at = word.indexOf(one)
        if (at === 0) return word.length === one.length ? 28 : 24
        return at > 0 ? 16 : forgiving && isSlip(one, word) ? 8 : 0
      }),
      rest.some((word) => word.startsWith(one)) ? 12 : 0,
    ),
  )
  const all = byWord.every(Boolean) ? Math.floor(byWord.reduce((a, b) => a + b, 0) / asked.length) : 0
  return Math.max(all, ...byWhole)
}

export function find<T extends Named>(known: T[], text: string): { item: T; score: number; guessed: boolean }[] {
  const asked = split(text)
  if (!asked.length) return []
  for (const guessed of [false, true]) {
    const found = known.map((item) => ({ item, score: fit(item, asked, guessed), guessed })).filter(({ score }) => score)
    if (found.length) return found.sort((a, b) => b.score - a.score)
  }
  return []
}
