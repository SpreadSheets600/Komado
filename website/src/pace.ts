const FAR = 1
const NOTICED = 0.03
const SETTLED = 0.01
const MOST = 0.08
const SEEKING = 2.5
const NUDGE_EVERY = 0.25
const TO_START = 0.25

export class Follower {
  speed = 1
  sought = -Infinity
  private drift: number | null = null
  private nudged = -Infinity
  private nudging = false

  steer(aim: number, position: number, now: number): number | null {
    const off = aim - position
    if (Math.abs(off) > FAR) {
      this.drift = null
      if (now <= this.sought + SEEKING) return null
      this.sought = now
      this.speed = 1
      return aim + TO_START
    }
    this.drift = this.drift === null ? off : this.drift * 0.85 + off * 0.15
    if (now > this.nudged + NUDGE_EVERY) {
      this.nudged = now
      this.nudging = Math.abs(this.drift) > (this.nudging ? SETTLED : NOTICED)
      const nudge = this.nudging ? Math.min(MOST, Math.max(-MOST, this.drift * 0.6)) : 0
      this.speed = Math.round((1 + nudge) * 500) / 500
    }
    return null
  }
}
