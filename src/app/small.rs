use super::*;

struct Small(Entity<Player>);

impl Render for Small {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        div().size_full().bg(black()).text_color(colors.text).font_family(SANS).child(self.0.clone())
    }
}

pub fn pop_out(window: &Window, cx: &mut App) {
    with_root(window, cx, |root, window, cx| {
        let Some(Page::Player(player)) = root.stack.last() else { return };
        let player = player.clone();
        const SIZE: Size<Pixels> = size(px(480.), px(270.));
        let corner = window.display(cx).map_or(point(px(0.), px(0.)), |display| {
            display.bounds().bottom_right() - point(SIZE.width + px(28.), SIZE.height + px(76.))
        });
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(corner, SIZE))),
            titlebar: None,
            kind: WindowKind::PopUp,
            inactive_frame_interval: None,
            app_id: Some("komado".into()),
            ..Default::default()
        };
        player.update(cx, |player, _| player.small = true);
        cx.observe_release(&player, |root, _, _| root.small = None).detach();
        let kept = player.clone();
        let small = cx.open_window(options, move |window, cx| {
            window.focus(&player.read(cx).focus.clone(), cx);
            cx.new(|_| Small(player))
        });
        root.pop(window, cx);
        cx.spawn(async move |root, cx| match small.await {
            Ok(small) => drop(root.update(cx, |root, _| root.small = Some(small.into()))),
            Err(error) => {
                log::error!("opening a small window: {error}");
                cx.update(|cx| put_back(kept, cx));
            }
        })
        .detach();
    });
}

pub fn pop_in(player: Entity<Player>, small: &mut Window, cx: &mut App) {
    small.remove_window();
    cx.defer(move |cx| put_back(player, cx));
}

fn put_back(player: Entity<Player>, cx: &mut App) {
    let nav = cx.global::<Nav>();
    let (main, root) = (nav.window, nav.root.clone());
    player.update(cx, |player, _| player.small = false);
    let shown = main.update(cx, |_, window, cx| {
        window.activate_window();
        root.update(cx, |root, cx| {
            root.small = None;
            root.stack.push(Page::Player(player));
            root.arrive(window, cx);
        })
    });
    if let Err(error) = shown.and_then(|shown| shown) {
        log::warn!("the app's window is gone: {error}");
    }
}
