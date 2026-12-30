use crate::core::Core;
use crate::library::downloads::{self, State};
use crate::library::model::{BlockKind, Entry, Kind, Progress, Work};
use crate::library::updates::look;
use crate::lists::anilist::{self, listings};
use crate::look::art::{ArtKey, Fit, Origin, load};
use crate::pages::novel::fetch_text;
use crate::sources::extensions::{
    Installed, Item, Items, Package, entries, find, from_any, from_fastest, install, sources, uninstall,
};
use crate::sources::trial;
use crate::watch::video::{self, Stream};
use futures::executor::block_on;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn package(root: &Path, folder: &str, apk: &str, pkg: &str, kind: Kind, core: &Core) -> Package {
    let folder = root.join(folder);
    let target = core.data.join("extensions");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::copy(folder.join(apk), target.join(format!("{pkg}-1.apk"))).unwrap();
    Package {
        pkg: pkg.into(),
        name: pkg.rsplit('.').next().unwrap().into(),
        version: "1.0".into(),
        code: 1,
        lang: "en".into(),
        adult: false,
        apk: String::new(),
        icon: String::new(),
        kind,
        signer: Some(std::fs::read_to_string(folder.join("signer.txt")).unwrap()),
        script: None,
    }
}

fn scripted(pkg: String, name: &str, kind: Kind, entry: Value, code: &str, core: &Core) -> Package {
    std::fs::write(core.data.join(format!("extensions/{pkg}-1.js")), format!("//{entry}\n{code}")).unwrap();
    Package {
        pkg,
        name: name.into(),
        version: "1.0".into(),
        code: 1,
        lang: "en".into(),
        adult: false,
        apk: String::new(),
        icon: String::new(),
        kind,
        signer: None,
        script: Some(entry),
    }
}

fn script(kind: Kind, core: &Core) -> Package {
    let entry = json!({
        "name": "Script", "id": 7, "lang": "en", "baseUrl": "http://fixture.test:8799",
        "isManga": kind == Kind::Manga, "itemType": if kind == Kind::Manga { 0 } else { 1 },
    });
    let code = include_str!("../tests/site/mangayomi.js");
    scripted(format!("mangayomi.{}", kind.unit()), "Script", kind, entry, code, core)
}

fn leave_key(work: &Work) {
    let keys = PathBuf::from(std::env::var_os("KOMADO_TEST_EXTENSIONS").unwrap());
    std::fs::write(keys.join(format!("{}.key", work.kind.shelf())), &work.key).unwrap();
}

async fn novel(core: &Core) {
    let entry = json!({ "id": "fixture.novels", "name": "Pages", "lang": "en", "site": "http://fixture.test:8799/" });
    let code = include_str!("../tests/site/lnreader.js");
    let package = scripted("lnreader.fixture".into(), "Pages", Kind::Novel, entry, code, core);
    let extension = install(core.clone(), package).await.unwrap();
    let source = &extension.sources[0];
    assert_eq!((source.lang.as_str(), source.supports_latest), ("en", Some(true)));
    let ask = async |method: &str, params: Value| -> Value {
        core.host.source(&extension, &source.id, method, params).await.unwrap()
    };
    let found = ask("popular", json!({ "page": 1 })).await;
    assert_eq!((&found["items"][0]["title"], &found["hasNextPage"]), (&json!("Fixture Novel"), &json!(true)));
    assert_eq!(ask("latest", json!({ "page": 2 })).await["hasNextPage"], false);
    let filters = ask("filters", json!({})).await;
    assert_eq!((&filters[0]["type"], &filters[0]["values"]), (&json!("select"), &json!(["Name", "New"])));
    assert_eq!(ask("search", json!({ "query": "", "filters": filters })).await["items"][0]["url"], "/novel/1");
    assert_eq!(ask("details", json!({ "url": "/novel/1" })).await["genres"], json!(["Action", "Drama"]));

    let wanted = Work { title: "Fixture Novel".into(), kind: Kind::Novel, ..Work::unknown("al:3".into(), 3) };
    let (_, link) = find(core, &wanted, &extension, source).await.unwrap().expect("the title is found");
    let entries = entries(core, Kind::Novel, &link).await.unwrap();
    assert_eq!((entries.len(), entries[0].number), (12, 12.), "the newest is first");
    let chapter = entries.into_iter().find(|entry| entry.number == 3.).unwrap();
    let item: Item = serde_json::from_value(found["items"][0].clone()).unwrap();
    let work = extension.work(source, &item);
    let text = fetch_text(core, &work, &chapter).await.unwrap();
    assert_eq!((text.len(), text[0].kind), (39, BlockKind::Heading));
    assert!(text[2].runs.iter().any(|run| run.italic && run.text == "Nobody counts lamps"), "{:?}", text[2]);
    ask("setPreference", json!({ "key": "signed", "value": true })).await;
    assert_eq!(ask("preferences", json!({})).await[0]["value"], true);
    assert_eq!(fetch_text(core, &work, &chapter).await.unwrap().len(), 40, "the plugin sees its setting");

    download(core, &work, &chapter).await;
    let progress =
        Progress { entry: chapter.key(), label: chapter.label(Kind::Novel), position: 9., total: 40., done: false };
    core.store.set_progress(&work, &progress).unwrap();
    leave_key(&work);
}

async fn through_script(core: &Core, kind: Kind, title: &str) -> (Installed, Work, Entry) {
    let extension = install(core.clone(), script(kind, core)).await.unwrap();
    let source = extension.sources[0].clone();
    let wanted = Work { title: title.into(), kind, ..Work::unknown("al:2".into(), 2) };
    let (score, link) = find(core, &wanted, &extension, &source).await.unwrap().expect("the title is found");
    assert!(score > 0.95);
    let found = entries(core, kind, &link).await.unwrap();
    assert_eq!((found.len(), found[0].number), (12, 12.), "the number comes from the name");
    let entry = found.into_iter().find(|entry| entry.number == 3.).unwrap();
    (extension, Work { link: Some(link), ..wanted }, entry)
}

async fn half_finish(core: &Core, kind: Kind, title: &str, method: &str) -> (Work, Entry) {
    let (extension, source) = sources(core, kind).remove(0);
    let wanted = Work { title: title.into(), kind, ..Work::unknown("al:1".into(), 1) };
    let (score, link) = find(core, &wanted, &extension, &source).await.unwrap().expect("the title is found");
    assert!(score > 0.95);
    let found: Items = core.host.source(&extension, &source.id, "popular", json!({ "page": 1 })).await.unwrap();
    let item: &Item = &found.items[0];
    let work = extension.work(&source, item);
    assert_eq!(work.link.as_ref(), Some(&link));
    let params = json!({ "url": link.url, "title": link.title });
    let entries: Vec<Entry> = core.host.source(&extension, &link.source, method, params).await.unwrap();
    assert_eq!((entries.len(), entries[0].number), (12, 12.));
    let entry = entries.into_iter().find(|entry| entry.number == 3.).unwrap();
    assert_eq!(entry.filler, kind == Kind::Anime);
    let progress = Progress { entry: entry.key(), label: entry.label(kind), position: 4., total: 8., done: false };
    core.store.set_progress(&work, &progress).unwrap();
    leave_key(&work);
    (work, entry)
}

async fn download(core: &Core, work: &Work, entry: &Entry) {
    downloads::add(core, work, &[entry]).unwrap();
    let kept = (0..240).find_map(|_| {
        std::thread::sleep(std::time::Duration::from_millis(250));
        let now = core.store.download(&work.key, &entry.key()).unwrap().unwrap();
        assert_ne!(now.state, State::Failed, "{:?}", now.error);
        (now.state == State::Done).then_some(now)
    });
    let kept = kept.expect("the download ends");
    assert!(kept.bytes > 0 && kept.done == kept.total, "{kept:?}");
    match work.kind {
        Kind::Manga => {
            let pages = downloads::pages(core, work, entry).unwrap();
            assert_eq!(pages.len(), 8);
            assert!(pages[0].ends_with("0001.png") || pages[0].ends_with("0001.jpg"), "{:?}", pages[0]);
            let key = ArtKey { origin: Origin::File(pages[1].clone().into()), fit: Fit::Page };
            let page = load(core.clone(), key, false).await.unwrap();
            assert_eq!((page.width, page.height), (600, 980));
        }
        Kind::Novel => assert_eq!(downloads::text(core, work, entry).unwrap().len(), 40),
        Kind::Anime => {
            let video = downloads::video(core, work, entry).unwrap();
            let playlist = url::Url::parse(&video.url).unwrap().to_file_path().unwrap();
            let text = std::fs::read_to_string(&playlist).unwrap();
            let pieces: Vec<_> = text.lines().filter(|line| !line.starts_with('#')).collect();
            assert!(!pieces.is_empty(), "{text}");
            for piece in pieces {
                assert!(playlist.with_file_name(piece).metadata().unwrap().len() > 0, "{piece}");
            }
        }
    }
}

fn fill_library(core: &Core) {
    let list = core.store.add_category("Weekend").unwrap();
    core.store.add_category("Read next").unwrap();
    for kind in Kind::ALL {
        let Ok((works, _)) = anilist::browse(core, listings(kind).nth(2).unwrap(), 1) else { return };
        for (ix, work) in works.iter().take(9).enumerate() {
            core.store.set_in_library(work, true).unwrap();
            core.store.set_category(&work.key, list, ix % 3 == 0).unwrap();
        }
    }
}

#[test]
fn extensions_give_pages_and_video() {
    let Some(root) = std::env::var_os("KOMADO_TEST_EXTENSIONS").map(PathBuf::from) else { return };
    let folders = directories::ProjectDirs::from("", "", "komado").unwrap();
    let core = Core::open(folders.data_dir().into(), folders.cache_dir().into()).unwrap();
    block_on(async {
        let manga = package(&root, "apk", "testext.apk", "com.mediumdev.scancore.testext", Kind::Manga, &core);
        let forged = Package { signer: Some("ab".repeat(32)), ..manga.clone() };
        assert!(install(core.clone(), forged).await.is_err(), "an extension signed by someone else is refused");
        let manga = package(&root, "apk", "testext.apk", &manga.pkg, Kind::Manga, &core);
        install(core.clone(), manga).await.unwrap();
        let anime = package(&root, "animeapk", "testanime.apk", "com.mediumdev.scancore.testanime", Kind::Anime, &core);
        install(core.clone(), anime).await.unwrap();

        novel(&core).await;
        let (work, chapter) = half_finish(&core, Kind::Manga, "Fixture One", "chapters").await;
        core.store.set_in_library(&work, true).unwrap();
        download(&core, &work, &chapter).await;
        let cover = load(core.clone(), ArtKey::cover(&work, Fit::Thumb).unwrap(), false).await.unwrap();
        assert_eq!((cover.width, cover.height), (300, 430));
        let link = work.link.unwrap();
        let first = link.clone();
        let saved = work.key;
        let extension = core.store.extension(&link.pkg).unwrap();
        let params = json!({ "url": chapter.url, "name": chapter.name });
        let pages: Vec<Value> = core.host.source(&extension, &link.source, "pages", params).await.unwrap();
        assert_eq!(pages.len(), 8);
        let origin =
            Origin::Source { pkg: link.pkg.into(), source: link.source.into(), page: pages[1].clone(), cover: false };
        let page = load(core.clone(), ArtKey { origin, fit: Fit::Page }, false).await.unwrap();
        assert_eq!((page.width, page.height), (600, 980));

        let (work, episode) = half_finish(&core, Kind::Anime, "Fixture Anime", "episodes").await;
        for (kind, title) in [
            (Kind::Manga, "Fixture One"),
            (Kind::Novel, "Fixture Novel"),
            (Kind::Anime, "Fixture Anime"),
            (Kind::Manga, "Nowhere"),
        ] {
            let (extension, source) = sources(&core, kind).remove(0);
            let wanted = Work { title: title.into(), kind, ..Work::unknown(String::new(), 0) };
            let mut told = Vec::new();
            trial::run(&core, &extension, &source, &wanted, |(found, _)| told.push(found)).await;
            if title == "Nowhere" {
                assert!(told.len() == 1 && told[0].is_err(), "{told:?}");
            } else {
                assert!(told.len() == 4 && told.iter().all(Result::is_ok), "{told:?}");
            }
        }
        download(&core, &work, &episode).await;
        video::prepare(core.clone(), Work { key: "other".into(), ..work.clone() }, episode.clone()).await;
        let (stream, _, videos) =
            core.videos.take(&Work { key: "other".into(), ..work.clone() }, &episode).expect("it was got ready");
        assert_eq!(videos.len(), 2);
        let video = stream.resolve(videos.iter().find(|v| v.title == "Alpha 720p").unwrap()).await.unwrap();
        assert!(video.url.ends_with("/video/index.m3u8"), "{}", video.url);
        assert!(video.headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("referer")), "{:?}", video.headers);

        let guest = Package { pkg: "mangayomi.Guest".into(), ..script(Kind::Manga, &core) };
        let dir = core.data.join("visiting");
        std::fs::create_dir_all(&dir).unwrap();
        let file = core.data.join("extensions/mangayomi.Chapter-1.js");
        std::fs::copy(file, dir.join("mangayomi.Guest-1.js")).unwrap();
        let report = trial::visit(&core, &guest, dir, std::future::pending()).await;
        assert_eq!((report.verdict, report.known), (trial::Verdict::Works, 0), "{report:?}");
        assert!(core.store.extension(&guest.pkg).is_err(), "it was only visiting");

        let (extension, work, chapter) = through_script(&core, Kind::Manga, "Fixture One").await;
        core.store.save_link(&work.key, work.link.as_ref().unwrap()).unwrap();
        let elsewhere = Work { link: Some(first), ..work.clone() };
        let gone = Entry { url: "/chapter/gone".into(), ..chapter.clone() };
        let ask = async |work: &Work, entry: &Entry| {
            let link = work.link.as_ref().unwrap();
            let extension = core.store.extension(&link.pkg)?;
            let params = json!({ "url": entry.url, "name": entry.name });
            let pages: Vec<Value> = core.host.source(&extension, &link.source, "pages", params).await?;
            anyhow::Ok((link.pkg.clone(), pages.len()))
        };
        let found = from_any(&core, &elsewhere, &gone, &ask).await.unwrap();
        assert_eq!(found, (extension.package.pkg.clone(), 8));
        let stays = format!("title.source:{}", work.key);
        core.store.set_setting(&stays, "1").unwrap();
        assert!(from_any(&core, &elsewhere, &gone, &ask).await.is_err(), "a chosen source stays");
        core.store.set_setting(&stays, "0").unwrap();
        let ask = async |work: &Work, _: &Entry| {
            let own = work.link == elsewhere.link;
            if own { std::future::pending().await } else { anyhow::Ok(work.link.clone()) }
        };
        assert_eq!(from_fastest(&core, &elsewhere, &chapter, ask).await.unwrap(), work.link);
        let link = work.link.unwrap();
        let source = link.source.clone();
        let params = json!({ "url": chapter.url, "name": chapter.name });
        let pages: Vec<Value> = core.host.source(&extension, &source, "pages", params).await.unwrap();
        assert_eq!(pages.len(), 8);
        let origin = Origin::Source {
            pkg: extension.package.pkg.clone().into(),
            source: source.into(),
            page: pages[1].clone(),
            cover: false,
        };
        let page = load(core.clone(), ArtKey { origin, fit: Fit::Page }, false).await.unwrap();
        assert_eq!((page.width, page.height), (600, 980));
        core.host.crash();
        let again = entries(&core, Kind::Manga, &link).await.unwrap();
        assert_eq!(again.len(), 12);
        let (during, ()) = futures::join!(entries(&core, Kind::Manga, &link), async { core.host.crash() });
        assert_eq!(during.unwrap().len(), 12);
        drop(futures::poll!(Box::pin(entries(&core, Kind::Manga, &link))));
        assert_eq!(core.host.waiting(), 0);

        core.store.save_link(&saved, &link).unwrap();

        let (extension, work, episode) = through_script(&core, Kind::Anime, "Fixture Anime").await;
        let source = work.link.as_ref().unwrap().source.clone();
        let ask = |method: &'static str, params: Value| core.host.source::<Value>(&extension, &source, method, params);
        let prefs = ask("preferences", json!({})).await.unwrap();
        assert!(prefs.as_array().unwrap().iter().any(|row| row["key"] == "komado.baseUrl"));
        assert!(ask("setPreference", json!({ "key": "komado.baseUrl", "value": "file:///etc/passwd" })).await.is_err());
        ask("setPreference", json!({ "key": "komado.baseUrl", "value": "http://fixture.test:8799/" })).await.unwrap();
        let prefs = ask("preferences", json!({})).await.unwrap();
        let site = prefs.as_array().unwrap().iter().find(|row| row["key"] == "komado.baseUrl").unwrap();
        assert_eq!(site["value"], "http://fixture.test:8799");
        let stream = Stream::open(core.clone(), &work, &episode).await.unwrap();
        let (_, videos) = stream.first().await.unwrap();
        assert_eq!(videos[0].title, "720p", "a setting's own default is used");
        let video = stream.resolve(&videos[0]).await.unwrap();
        assert!(video.url.ends_with("/video/index.m3u8"), "{}", video.url);
        ask("setPreference", json!({ "key": "komado.baseUrl", "value": "" })).await.unwrap();
        uninstall(core.clone(), extension).await.unwrap();

        let work = core.store.work(&saved).unwrap().unwrap();
        let mut known = entries(&core, Kind::Manga, work.link.as_ref().unwrap()).await.unwrap();
        known.drain(..2);
        core.store.save_entries(&saved, &known).unwrap();
        let new = look(&core, &work).await.unwrap();
        assert_eq!(new.iter().map(|entry| entry.number).collect::<Vec<_>>(), [12., 11.]);
        assert_eq!(core.store.found(9).unwrap().len(), 2);
        assert_eq!(core.store.library().unwrap()[0].left(), 12);
        fill_library(&core);
    });
}
