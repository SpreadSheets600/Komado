use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gilrs::{Axis, Button, EventType, Gilrs};
use gpui::{App, KeyDownEvent, KeyUpEvent, Keystroke, PlatformInput, ScrollDelta, ScrollEvent, point, px};
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(16);
const BEFORE_REPEAT: Duration = Duration::from_millis(420);
const REPEAT: Duration = Duration::from_millis(110);
const ROLL: f32 = 24.;

enum Press {
    Key(&'static str, bool),
    Scroll(f32),
}

pub fn start(cx: &App) {
    let (presses, mut pressed) = unbounded();
    std::thread::spawn(move || listen(&presses));
    cx.spawn(async move |cx| {
        while let Some(press) = pressed.next().await {
            cx.update(|cx| act(&press, cx));
        }
    })
    .detach();
}

fn listen(presses: &UnboundedSender<Press>) {
    let mut gilrs = match Gilrs::new() {
        Ok(gilrs) => gilrs,
        Err(error) => return log::warn!("controllers will not work: {error}"),
    };
    let mut held: Option<(&'static str, Instant)> = None;
    let mut leaning = None;
    let mut roll = 0.;
    let mut rolled = Instant::now();
    while !presses.is_closed() {
        let wait = (held.is_some() || roll != 0.).then_some(TICK);
        let event = gilrs.next_event_blocking(wait);
        let now = Instant::now();
        let press = |key| {
            presses.unbounded_send(Press::Key(key, false)).ok();
            matches!(key, "up" | "down" | "left" | "right").then_some((key, now + BEFORE_REPEAT))
        };
        match event.map(|event| (event.id, event.event)) {
            Some((_, EventType::ButtonPressed(button, _))) => {
                if let Some(key) = key(button) {
                    held = press(key);
                }
            }
            Some((_, EventType::ButtonReleased(button, _))) => {
                held = held.filter(|(held, _)| key(button) != Some(*held));
            }
            Some((id, EventType::AxisChanged(Axis::LeftStickX | Axis::LeftStickY, ..))) => {
                let pad = gilrs.gamepad(id);
                let lean = lean(pad.value(Axis::LeftStickX), pad.value(Axis::LeftStickY), leaning.is_some());
                if lean != leaning {
                    leaning = lean;
                    held = lean.and_then(press);
                }
            }
            Some((_, EventType::AxisChanged(Axis::RightStickY, value, _))) => {
                roll = if value.abs() > 0.15 { value } else { 0. };
            }
            Some((_, EventType::Disconnected)) => (held, leaning, roll) = (None, None, 0.),
            _ => {}
        }
        if let Some((key, at)) = &mut held
            && now >= *at
        {
            presses.unbounded_send(Press::Key(key, true)).ok();
            *at = now + REPEAT;
        }
        if roll != 0. && now - rolled >= TICK {
            presses.unbounded_send(Press::Scroll(roll * ROLL)).ok();
            rolled = now;
        }
    }
}

fn key(button: Button) -> Option<&'static str> {
    Some(match button {
        Button::South => "enter",
        Button::East => "escape",
        Button::West => "/",
        Button::North => "f",
        Button::Start => "space",
        Button::Select => "?",
        Button::LeftTrigger => "shift-tab",
        Button::RightTrigger => "tab",
        Button::LeftTrigger2 => "pageup",
        Button::RightTrigger2 => "pagedown",
        Button::DPadUp => "up",
        Button::DPadDown => "down",
        Button::DPadLeft => "left",
        Button::DPadRight => "right",
        _ => return None,
    })
}

fn lean(x: f32, y: f32, already: bool) -> Option<&'static str> {
    let far = if already { 0.4 } else { 0.6 };
    if x.abs().max(y.abs()) < far {
        return None;
    }
    Some(match x.abs() > y.abs() {
        true if x > 0. => "right",
        true => "left",
        false if y > 0. => "up",
        false => "down",
    })
}

fn act(press: &Press, cx: &mut App) {
    let Some(window) = cx.active_window() else { return };
    let done = window.update(cx, |_, window, cx| match press {
        Press::Key(key, is_held) => {
            let Ok(keystroke) = Keystroke::parse(key) else { return };
            let down = KeyDownEvent { keystroke: keystroke.clone(), is_held: *is_held, prefer_character_input: false };
            window.dispatch_event(PlatformInput::KeyDown(down), cx);
            window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
        }
        Press::Scroll(by) => {
            let size = window.viewport_size();
            let event = ScrollEvent {
                position: point(size.width / 2., size.height / 2.),
                delta: ScrollDelta::Pixels(point(px(0.), px(*by))),
                ..Default::default()
            };
            window.dispatch_event(PlatformInput::Scroll(event), cx);
        }
    });
    if let Err(error) = done {
        log::warn!("a button was lost: {error}");
    }
}
