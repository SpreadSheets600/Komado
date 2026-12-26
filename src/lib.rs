mod ahead;
mod aloud;
#[cfg(target_os = "android")]
mod android;
mod anilist;
mod anilist_sync;
mod app;
mod art;
mod assets;
mod backup;
#[cfg(not(target_os = "android"))]
mod browser;
mod cbz;
#[cfg(not(target_os = "android"))]
mod controller;
mod core;
mod downloads;
#[cfg(all(test, not(target_os = "android")))]
mod end_to_end;
mod extensions;
#[cfg(not(target_os = "android"))]
mod glimpse;
mod host;
mod input;
#[cfg(not(target_os = "android"))]
mod links;
mod local;
mod lock;
mod marks;
mod mascot;
mod measure;
mod model;
#[cfg(not(target_os = "android"))]
mod mpv;
mod opening;
mod order;
mod overlay;
mod pages;
mod party;
#[cfg(not(target_os = "android"))]
mod pipe;
mod pixel;
#[cfg(not(target_os = "android"))]
mod playing;
mod presence;
mod release;
mod search;
mod setup;
mod steer;
mod store;
mod subtitles;
mod theme;
mod trackers;
mod trial;
mod ui;
mod undo;
mod updates;
mod video;
mod voice;
mod waves;
mod year;

use crate::core::Core;
use gpui::{
    App, Bounds, Pixels, Size, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions, prelude::*, px, size,
};

fn start(core: Core, cx: &mut App) {
    if let Err(error) = cx.text_system().add_fonts(assets::fonts().map(Into::into).into()) {
        log::error!("loading fonts: {error}");
    }
    art::keep_within(&core);
    cx.set_global(theme::Theme::new(&core.store));
    cx.set_global(subtitles::Style::read(&core));
    if core.flag("look.calm") {
        cx.set_reduce_motion(true);
    }
    cx.set_global(core);
    cx.set_global(updates::Updates::default());
    cx.set_global(release::Step::default());
    input::bind_keys(cx);
    app::bind_keys(cx);

    let bounds =
        (!cfg!(target_os = "android")).then(|| WindowBounds::Windowed(Bounds::centered(None, first_size(), cx)));
    let options = WindowOptions {
        window_bounds: bounds,
        window_min_size: Some(size(px(360.), px(480.))),
        titlebar: Some(TitlebarOptions {
            title: Some("Komado".into()),
            appears_transparent: ui::wants_own_frame(),
            ..Default::default()
        }),
        window_decorations: ui::wants_own_frame().then_some(WindowDecorations::Client),
        app_id: Some("komado".into()),
        ..Default::default()
    };
    cx.open_window(options, |window, cx| cx.new(|cx| app::Root::new(window, cx))).detach_and_log_err(cx);
    cx.activate(true);
    #[cfg(not(target_os = "android"))]
    controller::start(cx);
    updates::check_if_due(cx);
    release::look_by_itself(cx);
    follow_downloads(cx);
    pages::settings::keep_own(cx);
    let core = Core::get(cx);
    anilist_sync::start(core.clone());
    std::thread::spawn(move || {
        #[cfg(not(target_os = "android"))]
        if let Err(error) = take_links(&core) {
            log::warn!("links will not open Komado: {error:#}");
        }
        release::tidy(&core);
        if let Err(error) = backup::copy_today(&core) {
            log::warn!("keeping a copy of the library: {error:#}");
        }
        match local::scan(&core, false) {
            Ok(0) => {}
            Ok(_) => core.queue.changed(),
            Err(error) => log::warn!("looking through your own files: {error:#}"),
        }
        trackers::deliver(&core)
    });
}

#[cfg(not(target_os = "android"))]
fn take_links(core: &Core) -> anyhow::Result<()> {
    const KNOWN: &str = "local.links";
    let app = std::env::current_exe()?;
    let app = app.to_string_lossy();
    if core.store.setting(KNOWN).as_deref() == Some(&*app) {
        return Ok(());
    }
    links::register(&app)?;
    core.store.set_setting(KNOWN, &app)
}

fn follow_downloads(cx: &mut App) {
    let core = Core::get(cx);
    downloads::start(&core);
    cx.spawn(async move |cx| {
        let (mut seen, mut counted) = (0, 0);
        let mut turn = 0u64;
        let mut rested = false;
        loop {
            turn += 1;
            cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
            if cfg!(target_os = "android")
                && turn.is_multiple_of(40)
                && core.store.next_download().is_ok_and(|d| d.is_some())
            {
                downloads::start(&core);
            }
            if turn.is_multiple_of(80) {
                core.host.rest();
            }
            cx.update(|cx| {
                #[cfg(not(target_os = "android"))]
                {
                    app::follow_links(cx);
                    playing::tell(cx);
                }
                presence::tell(cx);
            });
            let there = waves::awake();
            if !there && !rested {
                cx.update(app::rest);
            }
            rested = !there;
            let (version, progress) = (core.queue.version(), core.queue.progress());
            if version == seen && progress != counted {
                cx.update(app::downloading);
            }
            counted = progress;
            if version != seen {
                seen = version;
                let news = core.queue.take_news();
                cx.update(|cx| {
                    app::refresh(cx);
                    for text in news {
                        overlay::say(text, cx);
                    }
                });
            }
        }
    })
    .detach();
}

fn first_size() -> Size<Pixels> {
    let asked = std::env::var("KOMADO_SIZE").ok().and_then(|text| {
        let (width, height) = text.split_once('x')?;
        Some(size(px(width.parse().ok()?), px(height.parse().ok()?)))
    });
    asked.unwrap_or(size(px(1360.), px(860.)))
}

#[cfg(not(target_os = "android"))]
pub fn run() -> anyhow::Result<()> {
    use anyhow::Context as _;

    let first = std::env::args().nth(1);
    if first.as_deref() == Some(release::VERSION) {
        println!(env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,komado=info")).init();
    let folders =
        directories::ProjectDirs::from("", "", "komado").context("There is no home folder to keep data in.")?;
    if first.as_deref() == Some(release::RENEWED) {
        links::wait_until_left(folders.data_dir())?;
    }
    let Some(_door) = links::enter(folders.data_dir(), links::asked().as_deref())? else { return Ok(()) };
    let core = Core::open(folders.data_dir().into(), folders.cache_dir().into())?;
    let app = gpui_platform::application().with_assets(assets::Assets);
    let data = core.data.clone();
    app.on_open_urls(move |urls| {
        for url in urls {
            if let Err(error) = links::leave(&data, &url) {
                log::warn!("a link was lost: {error}");
            }
        }
    });
    app.run(move |cx| start(core, cx));
    Ok(())
}
