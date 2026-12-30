use super::*;

pub struct Row {
    title: SharedString,
    text: SharedString,
    control: Option<AnyElement>,
    wide: bool,
    below: Option<AnyElement>,
}

impl Row {
    pub fn new(title: impl Into<SharedString>, text: impl Into<SharedString>) -> Self {
        Self { title: title.into(), text: text.into(), control: None, wide: false, below: None }
    }

    pub fn bare(what: impl IntoElement) -> Self {
        Self::new("", "").below(what)
    }

    pub fn control(self, control: impl IntoElement) -> Self {
        Self { control: Some(control.into_any_element()), ..self }
    }

    pub fn wide(self, control: impl IntoElement) -> Self {
        Self { wide: true, ..self.control(control) }
    }

    pub fn below(self, what: impl IntoElement) -> Self {
        Self { below: Some(what.into_any_element()), ..self }
    }

    pub(super) fn says(&self, wanted: &str) -> bool {
        let text = format!("{} {}", self.title, self.text).to_lowercase();
        !self.title.is_empty() && wanted.split_whitespace().all(|word| text.contains(word))
    }

    fn draw(self, first: bool, narrow: bool, cx: &App) -> Div {
        let colors = palette(cx);
        let under = narrow && self.wide;
        let words = (!self.title.is_empty()).then(|| {
            let title = div().text_size(px(15.)).line_height(px(21.)).font_weight(FontWeight::SEMIBOLD);
            div().min_w_0().when(!under, |el| el.flex_1()).child(title.child(self.title)).when(
                !self.text.is_empty(),
                |el| {
                    el.child(
                        div()
                            .max_w(px(560.))
                            .text_size(px(13.5))
                            .line_height(px(20.))
                            .text_color(colors.muted)
                            .child(self.text),
                    )
                },
            )
        });
        let head = words.map(|words| {
            div()
                .flex()
                .gap(px(if under { 10. } else { 20. }))
                .map(|el| if under { el.flex_col().items_start() } else { el.items_center() })
                .child(words)
                .children(self.control.map(|control| div().flex_none().max_w_full().child(control)))
        });
        div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(14.))
            .py(px(14.))
            .when(!first, |el| el.border_t_1().border_color(colors.line))
            .children(head)
            .children(self.below)
    }
}

pub struct Group {
    pub(super) title: &'static str,
    about: Option<&'static str>,
    pub(super) rows: Vec<Row>,
}

impl Group {
    pub fn new(title: &'static str, rows: Vec<Row>) -> Self {
        Self { title, about: None, rows }
    }

    pub fn about(self, text: &'static str) -> Self {
        Self { about: Some(text), ..self }
    }

    pub(super) fn draw(self, narrow: bool, cx: &App) -> Div {
        let about = self
            .about
            .map(|text| div().text_size(px(14.)).line_height(px(21.)).text_color(palette(cx).muted).child(text));
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(heading(self.title, cx))
            .children(about)
            .child(div().pt(px(8.)).child(listed(self.rows, narrow, cx)))
    }
}

pub fn listed(rows: Vec<Row>, narrow: bool, cx: &App) -> Div {
    let rows = rows.into_iter().enumerate().map(|(ix, row)| row.draw(ix == 0, narrow, cx));
    panel(cx).py(px(4.)).children(rows)
}

type Choice = (&'static str, &'static str);

pub(super) fn save(key: &str, value: &str, cx: &mut App) {
    let core = Core::get(cx);
    if let Err(error) = core.store.set_setting(key, value) {
        return say(format!("That was not kept. {error}"), cx);
    }
    cx.global_mut::<Theme>().read(&core.store);
    match key {
        "language" => keep_own(cx),
        "look.calm" => cx.set_reduce_motion(value == "1"),
        key if key.starts_with("voice.") => aloud::again(),
        "art.space" => art::keep_within(&core),
        anilist_sync::LIBRARY | anilist_sync::REMOVE => anilist_sync::shortly(),
        _ => {}
    }
    cx.refresh_windows();
}

pub(super) fn picker(
    id: &'static str,
    title: &'static str,
    choices: &'static [Choice],
    now: String,
    cx: &App,
    on_pick: impl Fn(&'static str, &mut App) + 'static,
) -> AnyElement {
    let longest = choices.iter().map(|(_, label)| label.chars().count()).max().unwrap_or(0);
    if choices.len() as f32 * (longest as f32 * 7.8 + 36.) < 310. {
        let chosen = choices.iter().find(|(value, _)| *value == now).map_or("", |(value, _)| *value);
        return segmented(id, choices, chosen, cx, move |value, _, cx| on_pick(value, cx)).into_any_element();
    }
    let label = choices.iter().find(|(value, _)| *value == now).map_or(now.clone(), |(_, label)| label.to_string());
    let on_pick = Rc::new(on_pick);
    let colors = palette(cx);
    stepped(pressable(div().id(id), format!("{title}: {label}"), cx), colors.raised, colors.text.opacity(0.08))
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(40.))
        .pl(px(14.))
        .pr(px(6.))
        .text_size(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .child(label)
        .child(icon("arrow-up-down", 24., colors.accent))
        .on_click(move |event, window, cx| {
            let (now, on_pick) = (now.clone(), on_pick.clone());
            menu(title, event.position(), window, cx, move |_| {
                let items = choices.iter().map(|(value, label)| {
                    let on_pick = on_pick.clone();
                    Item::choice(*label, *value == now, move |_, cx| on_pick(value, cx))
                });
                items.collect()
            });
        })
        .into_any_element()
}

pub(super) fn kept(key: &str, fallback: &str, cx: &App) -> String {
    Core::get(cx).store.setting(key).unwrap_or_else(|| fallback.to_owned())
}

pub fn pick(
    key: &'static str,
    title: &'static str,
    text: &'static str,
    choices: &'static [Choice],
    fallback: &str,
    cx: &App,
) -> Row {
    Row::new(title, text).wide(picker(key, title, choices, kept(key, fallback, cx), cx, move |v, cx| save(key, v, cx)))
}

pub(super) fn toggle(key: &'static str, title: &'static str, text: &'static str, usual: bool, cx: &App) -> Row {
    let on = kept(key, if usual { "1" } else { "0" }, cx) == "1";
    let switch = switch(key, title, on, cx).on_click(move |_, _, cx| save(key, if on { "0" } else { "1" }, cx));
    Row::new(title, text).control(switch)
}

pub(super) fn paper(cx: &App) -> Map<String, Value> {
    serde_json::from_str(&kept(PAPER, "{}", cx)).unwrap_or_default()
}

pub(super) fn change_paper(name: &str, value: Value, cx: &mut App) {
    let mut all = paper(cx);
    all.insert(name.into(), value);
    save(PAPER, &Value::Object(all).to_string(), cx);
}

pub(super) fn paper_toggle(name: &'static str, title: &'static str, text: &'static str, cx: &App) -> Row {
    let on = paper(cx).get(name).and_then(Value::as_bool).unwrap_or(false);
    let switch = switch(name, title, on, cx).on_click(move |_, _, cx| change_paper(name, Value::Bool(!on), cx));
    Row::new(title, text).control(switch)
}
