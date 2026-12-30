use super::*;

pub(super) fn copy(key: &ArtKey, cx: &mut App) {
    let path = art::file(&Core::get(cx), key);
    cx.spawn(async move |cx| {
        let read = blocking::unblock(move || -> Result<Image> {
            let format = image::ImageReader::open(&path)?.with_guessed_format()?.format();
            let bytes = std::fs::read(&path)?;
            Ok(match format {
                Some(image::ImageFormat::Png) => Image::from_bytes(ImageFormat::Png, bytes),
                Some(image::ImageFormat::Jpeg) => Image::from_bytes(ImageFormat::Jpeg, bytes),
                _ => {
                    let mut png = std::io::Cursor::new(Vec::new());
                    image::load_from_memory(&bytes)?.write_to(&mut png, image::ImageFormat::Png)?;
                    Image::from_bytes(ImageFormat::Png, png.into_inner())
                }
            })
        })
        .await;
        cx.update(|cx| match read {
            Ok(picture) => {
                cx.write_to_clipboard(ClipboardItem::new_image(&picture));
                say("Copied.", cx)
            }
            Err(error) => say(format!("The page was not copied. {error}"), cx),
        });
    })
    .detach();
}

pub(super) fn downloaded(core: &Core, work: &Work, entry: &Entry) -> Option<Vec<Origin>> {
    let pages = downloads::pages(core, work, entry)?;
    Some(pages.into_iter().map(|path| Origin::File(path.into())).collect())
}

pub(super) fn save(key: &ArtKey, name: &str, cx: &mut App) {
    let from = art::file(&Core::get(cx), key);
    let name: String = name.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let saved = async move {
        blocking::unblock(move || -> Result<String> {
            let format = image::ImageReader::open(&from)?.with_guessed_format()?.format();
            let kind = format.and_then(|format| format.extensions_str().first().copied()).unwrap_or("jpg");
            let name = format!("{name}.{kind}");
            #[cfg(target_os = "android")]
            {
                crate::system::android::save_picture(&from, &name)?;
                Ok("Saved to your pictures.".into())
            }
            #[cfg(not(target_os = "android"))]
            {
                let folder = crate::pages::pictures()?;
                std::fs::copy(from, folder.join(name))?;
                Ok(format!("Saved to {}.", folder.display()))
            }
        })
        .await
    };
    cx.spawn(async move |cx| {
        let text = saved.await.unwrap_or_else(|error| format!("The page was not saved. {error}"));
        cx.update(|cx| say(text, cx));
    })
    .detach();
}

pub(super) fn make_cover(key: &ArtKey, work: &Work, cx: &mut App) {
    let (core, work, file) = (Core::get(cx), work.clone(), art::file(&Core::get(cx), key));
    cx.spawn(async move |cx| {
        let made = blocking::unblock(move || -> Result<()> {
            let cover = local::cover_from(&core, &work.key, &std::fs::read(file)?)?;
            core.store.set_own(&work.key, &Own { cover, ..core.store.own(&work.key) })?;
            core.store.save_work(&work)
        })
        .await;
        let text = match made {
            Ok(()) => "This page is the cover now. Edit the title to go back to the one before.".to_owned(),
            Err(error) => format!("The cover was not changed. {error}"),
        };
        cx.update(|cx| say(text, cx));
    })
    .detach();
}
