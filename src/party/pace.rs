use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

pub const LEAD: f64 = 0.3;
const CLOSE: f64 = 0.06;
const NEAR: f64 = 0.25;
const FAR: f64 = 1.;
const NOTICED: f64 = 0.03;
const SETTLED: f64 = 0.01;
const MOST: f64 = 0.08;
const SEEKING: f64 = 2.5;
const NUDGE_EVERY: f64 = 0.25;
const TO_START: f64 = 0.25;
const SAMPLES: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Act {
    Play,
    Pause(f64),
    Seek(f64),
    Speed(f64),
    Next,
    Previous,
}

impl Act {
    pub fn is_sane(&self) -> bool {
        match self {
            Act::Pause(at) | Act::Seek(at) => at.is_finite() && *at >= 0.,
            Act::Speed(speed) => (0.25..=4.).contains(speed),
            Act::Play | Act::Next | Act::Previous => true,
        }
    }

    pub fn told(&self) -> &'static str {
        match self {
            Act::Play => "went on",
            Act::Pause(_) => "paused",
            Act::Seek(_) => "moved to another place",
            Act::Speed(_) => "changed the speed",
            Act::Next => "chose the next episode",
            Act::Previous => "chose the episode before",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    pub place: u64,
    pub at: f64,
    pub since: f64,
    pub speed: f64,
    pub playing: bool,
    pub held: bool,
}

impl Scene {
    pub fn open(place: u64, at: f64) -> Self {
        Self { place, at, since: 0., speed: 1., playing: true, held: true }
    }

    pub fn moves(&self) -> bool {
        self.playing && !self.held
    }

    pub fn position(&self, now: f64) -> f64 {
        if self.moves() { self.at + (now - self.since).max(0.) * self.speed } else { self.at }
    }

    pub fn act(&mut self, act: Act, now: f64) {
        let here = self.position(now);
        match act {
            Act::Play if self.playing => {}
            Act::Play => (self.playing, self.since) = (true, now + LEAD),
            Act::Pause(at) => {
                (self.playing, self.held, self.at) = (false, false, at);
                self.place += 1;
            }
            Act::Seek(to) => {
                (self.held, self.at) = (self.playing, to);
                self.place += 1;
            }
            Act::Speed(speed) => (self.at, self.since, self.speed) = (here, now, speed),
            Act::Next | Act::Previous => {}
        }
    }

    pub fn hold(&mut self, now: f64) {
        (self.at, self.held) = (self.position(now), true);
        self.place += 1;
    }

    pub fn go_on(&mut self, now: f64) {
        (self.held, self.since) = (false, now + LEAD);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Shown {
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub busy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Order {
    Play,
    Pause,
    Seek(f64),
    Speed(f64),
}

#[derive(Default)]
pub struct Follower {
    place: Option<u64>,
    sought: Option<f64>,
    drift: Option<f64>,
    nudging: bool,
    nudged: f64,
    speed: Option<f64>,
}

impl Follower {
    pub fn speed(&self) -> f64 {
        self.speed.unwrap_or(1.)
    }

    pub fn steer(&mut self, scene: &Scene, shown: &Shown, now: f64) -> (Vec<Order>, bool) {
        let mut orders = Vec::new();
        let aim = scene.position(now);
        if self.place != Some(scene.place) {
            self.drift = None;
        }
        if !scene.moves() {
            if !shown.paused {
                orders.push(Order::Pause);
            }
            self.set_speed(scene.speed, &mut orders);
            let off = (shown.position - aim).abs();
            let new = self.place != Some(scene.place) && off > CLOSE;
            let lost = off > NEAR && self.may_seek(now);
            if (new || lost) && !shown.busy {
                orders.push(Order::Seek(aim));
                self.sought = Some(now);
            }
            if !shown.busy {
                self.place = Some(scene.place);
            }
            return (orders, shown.paused && !shown.busy && off < NEAR);
        }
        if shown.duration > 0. && aim > shown.duration - NEAR {
            return (orders, true);
        }
        if shown.busy {
            self.drift = None;
            return (orders, false);
        }
        self.place = Some(scene.place);
        if shown.paused {
            if now >= scene.since {
                orders.push(Order::Play);
            }
            return (orders, true);
        }
        let drift = aim - shown.position;
        if drift.abs() > FAR {
            if self.may_seek(now) {
                orders.push(Order::Seek(aim + TO_START * scene.speed));
                self.set_speed(scene.speed, &mut orders);
                self.sought = Some(now);
            }
            self.drift = None;
            return (orders, true);
        }
        let drift = self.drift.map_or(drift, |before| before * 0.85 + drift * 0.15);
        self.drift = Some(drift);
        if now > self.nudged + NUDGE_EVERY {
            self.nudged = now;
            self.nudging = drift.abs() > if self.nudging { SETTLED } else { NOTICED };
            let nudge = if self.nudging { (drift * 0.6).clamp(-MOST, MOST) } else { 0. };
            self.set_speed(scene.speed * (1. + nudge), &mut orders);
        }
        (orders, true)
    }

    fn may_seek(&self, now: f64) -> bool {
        self.sought.is_none_or(|at| now > at + SEEKING)
    }

    fn set_speed(&mut self, speed: f64, orders: &mut Vec<Order>) {
        let speed = (speed * 500.).round() / 500.;
        if self.speed != Some(speed) {
            self.speed = Some(speed);
            orders.push(Order::Speed(speed));
        }
    }
}

#[derive(Default)]
pub struct Clock(VecDeque<(f64, f64)>);

impl Clock {
    pub fn heard(&mut self, asked: f64, theirs: f64, now: f64) {
        if self.0.len() == SAMPLES {
            self.0.pop_front();
        }
        self.0.push_back((now - asked, theirs - (asked + now) / 2.));
    }

    pub fn ahead(&self) -> f64 {
        self.0.iter().min_by(|one, other| one.0.total_cmp(&other.0)).map_or(0., |(_, ahead)| *ahead)
    }

    pub fn is_set(&self) -> bool {
        self.0.len() > 2
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub struct Screen {
        pub position: f64,
        pub paused: bool,
        speed: f64,
        rate: f64,
        slowness: f64,
        landing: Option<(f64, f64)>,
    }

    impl Screen {
        pub fn new(rate: f64, slowness: f64) -> Self {
            Self { position: 0., paused: true, speed: 1., rate, slowness, landing: None }
        }

        pub fn shown(&self) -> Shown {
            Shown { position: self.position, duration: 1400., paused: self.paused, busy: self.landing.is_some() }
        }

        pub fn stall(&mut self, now: f64, seconds: f64) {
            self.landing = Some((now + seconds, self.position));
        }

        pub fn pass(&mut self, seconds: f64, now: f64) {
            if let Some((when, to)) = self.landing {
                if now >= when {
                    (self.position, self.landing) = (to, None);
                }
            } else if !self.paused {
                self.position += seconds * self.speed * self.rate;
            }
        }

        pub fn obey(&mut self, orders: Vec<Order>, now: f64) {
            for order in orders {
                match order {
                    Order::Play => self.paused = false,
                    Order::Pause => self.paused = true,
                    Order::Speed(speed) => self.speed = speed,
                    Order::Seek(to) => self.landing = Some((now + self.slowness, to)),
                }
            }
        }
    }

    #[test]
    fn a_player_falls_into_step_and_stays() {
        let mut scene = Scene::open(1, 100.);
        scene.go_on(0.);
        let mut follower = Follower::default();
        let mut screen = Screen::new(1.002, 0.4);
        let (mut now, mut furthest) = (0., 0_f64);
        while now < 60. {
            let (orders, _) = follower.steer(&scene, &screen.shown(), now);
            screen.obey(orders, now);
            now += 0.02;
            screen.pass(0.02, now);
            if now > 12. {
                furthest = furthest.max((scene.position(now) - screen.position).abs());
            }
        }
        assert!(furthest < 0.04, "{furthest} seconds apart");

        scene.act(Act::Pause(screen.position - 0.5), now);
        for _ in 0..60 {
            let (orders, _) = follower.steer(&scene, &screen.shown(), now);
            screen.obey(orders, now);
            now += 0.02;
            screen.pass(0.02, now);
        }
        assert!(screen.paused && (screen.position - scene.at).abs() < 0.001);
    }

    #[test]
    fn the_quickest_answer_sets_the_clock() {
        let mut clock = Clock::default();
        for (there, back) in [(0.3, 0.02), (0.021, 0.02), (0.02, 0.5)] {
            clock.heard(10., 510. + there, 10. + there + back);
        }
        assert!((clock.ahead() - 500.).abs() < 0.002);
    }

    #[test]
    fn a_scene_only_moves_while_it_plays() {
        let mut scene = Scene::open(1, 5.);
        assert_eq!(scene.position(9.), 5.);
        scene.go_on(10.);
        assert_eq!(scene.position(10.1), 5.);
        assert!((scene.position(11. + LEAD) - 6.).abs() < 1e-9);
        scene.act(Act::Speed(2.), 11. + LEAD);
        assert!((scene.position(12. + LEAD) - 8.).abs() < 1e-9);
        scene.act(Act::Seek(50.), 13.);
        assert!(scene.held && scene.position(99.) == 50.);
        assert!(!Act::Seek(f64::NAN).is_sane() && !Act::Speed(0.).is_sane() && Act::Pause(3.).is_sane());
    }
}
