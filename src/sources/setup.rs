use crate::core::Core;
use crate::sources::extensions::{self, AT_ONCE, Package, Repo};
use anyhow::{Context as _, Result, ensure};
use base64::{Engine as _, prelude::BASE64_URL_SAFE_NO_PAD};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use futures::{StreamExt, future::join_all, stream};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, io::Read};
use url::Url;

const LINK: &str = "komado://setup/";
const LONGEST: u64 = 256 << 10;
const MOST_REPOS: usize = 40;
const MOST_EXTENSIONS: usize = 400;

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Setup {
    pub repos: Vec<String>,
    pub extensions: Vec<String>,
}

#[derive(Default)]
pub struct Offer {
    pub repos: Vec<Repo>,
    pub packages: Vec<Package>,
    pub troubles: Vec<String>,
}

pub fn count(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

fn repositories(all: usize) -> String {
    count(all, "repository", "repositories")
}

pub fn named(repos: usize, extensions: usize) -> String {
    match (repos, extensions) {
        (_, 0) => repositories(repos),
        (0, _) => count(extensions, "extension", "extensions"),
        _ => format!("{} and {}", repositories(repos), count(extensions, "extension", "extensions")),
    }
}

fn holds_no_secret(address: &str) -> bool {
    let bare = |url: Url| url.username().is_empty() && url.password().is_none() && url.query().is_none();
    Url::parse(address).is_ok_and(bare)
}

impl Setup {
    pub fn mine(core: &Core) -> Result<Self> {
        let mut repos = core.store.repos()?;
        repos.retain(|repo| holds_no_secret(&repo.url));
        let offered: HashSet<_> = repos.iter().flat_map(|repo| &repo.packages).map(|package| &package.pkg).collect();
        let installed = extensions::in_order(core)?.into_iter().map(|extension| extension.package.pkg);
        let extensions = installed.filter(|pkg| offered.contains(pkg)).collect();
        let repos: Vec<_> = repos.into_iter().map(|repo| repo.url).collect();
        ensure!(!repos.is_empty(), "The links of your repositories hold a key, so they are not shared.");
        Ok(Self { repos, extensions })
    }

    pub fn link(&self) -> Result<String> {
        let mut out = GzEncoder::new(Vec::new(), Compression::best());
        serde_json::to_writer(&mut out, self)?;
        Ok(format!("{LINK}{}", BASE64_URL_SAFE_NO_PAD.encode(out.finish()?)))
    }

    pub fn invitation(&self) -> Result<String> {
        let what = named(self.repos.len(), self.extensions.len());
        Ok(format!("My Komado setup: {what}. Open this, or paste it in Komado under Extensions.\n{}", self.link()?))
    }

    fn read(code: &str) -> Result<Self> {
        let mut plain = Vec::new();
        GzDecoder::new(&*BASE64_URL_SAFE_NO_PAD.decode(code)?).take(LONGEST).read_to_end(&mut plain)?;
        Ok(serde_json::from_slice(&plain)?)
    }
}

pub fn find(text: &str) -> Option<Result<Setup>> {
    let code = text.split_once(LINK)?.1.split_whitespace().next().unwrap_or_default();
    let setup = Setup::read(code).context("A piece of this link is missing. Copy all of it, or ask for it again.");
    Some(setup.and_then(|setup| {
        let small = setup.repos.len() <= MOST_REPOS && setup.extensions.len() <= MOST_EXTENSIONS;
        ensure!(small, "There is too much in this setup.");
        Ok(setup)
    }))
}

pub async fn look(core: &Core, repos: &[String], wanted: &[String]) -> Offer {
    let mut offer = Offer::default();
    let known = core.store.repos().unwrap_or_default();
    let mut asked = HashSet::new();
    let unknown = repos.iter().filter(|url| asked.insert(*url) && known.iter().all(|repo| repo.url != **url));
    let unknown = unknown.map(|url| async move {
        let (core, address) = (core.clone(), url.clone());
        (url, blocking::unblock(move || extensions::fetch_repo(&core, &address)).await)
    });
    for (url, found) in join_all(unknown).await {
        match found {
            Ok(repo) => offer.repos.push(repo),
            Err(error) => offer.troubles.push(format!("{url}: {error}")),
        }
    }
    let installed = core.store.extensions().unwrap_or_default();
    let mut seen: HashSet<_> = installed.iter().map(|extension| &extension.package.pkg).collect();
    for pkg in wanted {
        if extensions::is_own(pkg) || !seen.insert(pkg) {
            continue;
        }
        let mut offered = known.iter().chain(&offer.repos).flat_map(|repo| &repo.packages);
        match offered.find(|package| package.pkg == *pkg) {
            Some(package) => offer.packages.push(package.clone()),
            None => offer.troubles.push(format!("{pkg}: No repository has it now.")),
        }
    }
    offer
}

pub async fn add(core: &Core, offer: &Offer, mut told: impl FnMut(usize)) -> Vec<String> {
    let mut troubles = Vec::new();
    for repo in &offer.repos {
        if let Err(error) = core.store.save_repo(repo) {
            troubles.push(format!("{}: {error}", repo.name));
        }
    }
    let adding = offer
        .packages
        .iter()
        .map(|package| async move { (package, extensions::install(core.clone(), package.clone()).await) });
    let mut adding = stream::iter(adding).buffer_unordered(AT_ONCE);
    let mut done = 0;
    while let Some((package, added)) = adding.next().await {
        if let Err(error) = added {
            troubles.push(format!("{}: {error}", package.name));
        }
        done += 1;
        told(done);
    }
    troubles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setup_comes_back_out_of_a_message() {
        let setup = Setup {
            repos: vec!["https://example.org/index.json".into()],
            extensions: vec!["eu.kanade.tachiyomi.extension.en.site".into(), "lnreader.some_site".into()],
        };
        let message = format!("Look at this! {} Bye", setup.invitation().unwrap());
        assert_eq!(find(&message).unwrap().unwrap(), setup);
        assert!(find("https://example.org/index.json").is_none());
        let link = setup.link().unwrap();
        assert!(find(&link[..link.len() - 9]).unwrap().is_err(), "a cut link is refused");
        assert!(find(LINK).unwrap().is_err());
    }

    #[test]
    fn a_link_cannot_ask_for_everything() {
        let setup = Setup { repos: vec!["https://example.org/".into(); MOST_REPOS + 1], extensions: Vec::new() };
        assert!(find(&setup.link().unwrap()).unwrap().is_err());
    }

    #[test]
    fn keys_in_addresses_are_not_shared() {
        assert!(holds_no_secret("https://example.org/a/index.json"));
        for address in ["https://me:key@example.org/", "https://me@example.org/", "https://example.org/?token=1"] {
            assert!(!holds_no_secret(address), "{address}");
        }
    }
}
