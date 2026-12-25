import { variables } from './palette'

const root = document.documentElement
const kept = localStorage.getItem('accent')?.split(',').map(Number)
const light = localStorage.getItem('light')
root.classList.add('js')
if (localStorage.getItem('folded')) root.dataset.folded = ''
if (light) root.dataset.light = light
if (kept?.length === 3 && kept.every(Number.isFinite)) {
  const isLight = light ? light === 'true' : matchMedia('(prefers-color-scheme: light)').matches
  root.style.cssText = variables({ h: kept[0]!, s: kept[1]!, l: kept[2]! }, isLight)
}
