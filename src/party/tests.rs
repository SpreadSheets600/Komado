use super::{pace::tests::Screen, *};
use crate::library::model::{Block, BlockKind, Kind};
use crate::look::art::Origin;
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, TcpStream},
};

fn core(name: &str) -> (std::path::PathBuf, Core) {
    let folder = std::env::temp_dir().join(format!("komado-party-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&folder).ok();
    std::fs::create_dir_all(&folder).unwrap();
    let core = Core::open(folder.join("data"), folder.join("cache")).unwrap();
    (folder, core)
}

fn skewed(mut party: Arc<Party>, skew: f64) -> Arc<Party> {
    Arc::get_mut(&mut party).unwrap().skew = skew;
    party
}

struct Seat {
    party: Arc<Party>,
    follower: Follower,
    screen: Screen,
    from: f64,
}

impl Seat {
    fn new(party: &Arc<Party>, rate: f64, slowness: f64) -> Self {
        let from = party.own_now();
        Self { party: party.clone(), follower: Follower::default(), screen: Screen::new(rate, slowness), from }
    }

    fn step(&mut self, seconds: f64) {
        let now = self.party.own_now() - self.from;
        self.screen.pass(seconds, now);
        let orders = self.party.steer(&mut self.follower, &self.screen.shown());
        self.screen.obey(orders, &self.follower, now);
    }
}

fn play(seats: &mut [Seat], seconds: f64, mut look: impl FnMut(f64, f64)) {
    let start = Instant::now();
    let mut before = start;
    while start.elapsed().as_secs_f64() < seconds {
        std::thread::sleep(Duration::from_millis(10));
        let passed = before.elapsed().as_secs_f64();
        before = Instant::now();
        for seat in seats.iter_mut() {
            seat.step(passed);
        }
        let places = || seats.iter().map(|seat| seat.screen.position);
        let apart = places().fold(f64::MIN, f64::max) - places().fold(f64::MAX, f64::min);
        look(start.elapsed().as_secs_f64(), apart);
    }
}

fn wait_for(what: &str, mut there: impl FnMut() -> bool) {
    let start = Instant::now();
    while !there() {
        assert!(start.elapsed() < Duration::from_secs(20), "{what} did not happen");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn get(url: &str, range: Option<&str>) -> (String, Vec<u8>) {
    let url = url::Url::parse(url).unwrap();
    let mut line = TcpStream::connect((url.host_str().unwrap(), url.port().unwrap())).unwrap();
    let range = range.map(|range| format!("Range: {range}\r\n")).unwrap_or_default();
    line.write_all(format!("GET {} HTTP/1.1\r\nHost: x\r\n{range}\r\n", url.path()).as_bytes()).unwrap();
    let mut all = Vec::new();
    line.read_to_end(&mut all).unwrap();
    let end = all.windows(4).position(|four| four == b"\r\n\r\n").unwrap();
    (String::from_utf8(all[..end].to_vec()).unwrap(), all[end + 4..].to_vec())
}

#[test]
fn codes_are_read_as_people_write_them() {
    let code = new_code().unwrap();
    assert_eq!(read_code(&code), Some(code.clone()));
    assert_eq!(read_code(&invitation(&code)), Some(code.clone()));
    assert_eq!(read_code(" 7kq2 m9xo "), Some("7KQ2-M9X0".into()));
    assert_eq!(read_code("7KQ2-M9X"), None);
    assert_eq!(read_code("7KQ2-M9X!"), None);
    assert_ne!(keys("7KQ2-M9X0").unwrap().1, keys("7KQ2-M9X1").unwrap().1);
}

struct Table {
    core: Core,
    place: EndpointAddr,
    token: [u8; 32],
}

type Visit = tokio::task::JoinHandle<Result<()>>;

impl Table {
    fn new(core: &Core, host: &Arc<Party>) -> Self {
        let (key, token) = keys(&host.code).unwrap();
        let place = RUNTIME.block_on(async {
            let endpoint = endpoint(key, true).await.unwrap();
            let port = endpoint.bound_sockets().iter().find(|place| place.is_ipv4()).unwrap().port();
            let place = EndpointAddr::new(endpoint.id()).with_ip_addr((Ipv4Addr::LOCALHOST, port).into());
            tokio::spawn(host.clone().host(endpoint, token));
            place
        });
        Self { core: core.clone(), place, token }
    }

    fn come(&self, token: [u8; 32], skew: f64) -> (Arc<Party>, Visit) {
        let guest = skewed(Party::new(&self.core, "7KQ2-M9X0".into(), false), skew);
        let (party, place) = (guest.clone(), self.place.clone());
        let visit = RUNTIME.spawn(async move {
            let endpoint = endpoint(SecretKey::generate(), true).await?;
            party.visit(&endpoint, place, token).await
        });
        (guest, visit)
    }
}

#[test]
fn a_party_reads_the_same_page() {
    let (folder, core) = core("reads");
    let host = Party::new(&core, "7KQ2-M9X0".into(), true);
    let table = Table::new(&core, &host);
    let (fox, _fox_visit) = table.come(table.token, 0.);
    wait_for("the first guest", || fox.stage() == Stage::On);

    let page = |n: u8| {
        let path = folder.join(format!("{n}.png"));
        std::fs::write(&path, [n; 9]).unwrap();
        Origin::File(path.into())
    };
    let book = |kind: Kind| Book {
        number: 0,
        kind,
        title: "A book".into(),
        label: "Chapter 1".into(),
        previous: false,
        next: true,
        strip: false,
        right_to_left: true,
        pages: Vec::new(),
    };
    let first = host.open_book(book(Kind::Manga), Contents::Pages(vec![page(1), page(2)]), 1.).unwrap();
    wait_for("the book", || fox.turn().book == first);
    let shared = fox.book().unwrap();
    assert_eq!(get(&shared.pages[1], None).1, [2; 9]);

    let (owl, _owl_visit) = table.come(table.token, 0.);
    wait_for("the book for who came late", || owl.turn() == host.turn() && owl.book_number() == Some(first));
    owl.read_at(first, 0., true);
    wait_for("the turn", || fox.turn() == Turn { book: first, count: 1, who: owl.me(), at: 0. });
    fox.read_at(first, 1., false);
    fox.read_at(first + 1, 0., true);
    fox.read_at(first, -3., true);
    fox.ask_beside(first, false);
    fox.ask_beside(first, true);
    wait_for("the wish", || host.wishes() == [Act::Next]);
    assert_eq!((host.turn().count, host.turn().who), (1, owl.me()));
    wait_for("the places", || owl.places() == [(HOST, 1.), (fox.me(), 1.), (owl.me(), 0.)]);

    let picture = Block { kind: BlockKind::Image, runs: Vec::new(), url: Some("https://example.org/secret".into()) };
    let text = Block { kind: BlockKind::Text, runs: Vec::new(), url: None };
    let contents = Contents::Text { blocks: vec![text, picture], pictures: vec![page(3)] };
    let second = host.open_book(book(Kind::Novel), contents, 0.).unwrap();
    wait_for("the novel", || fox.book_number() == Some(second));
    assert!(get(&shared.pages[1], None).0.starts_with("HTTP/1.1 404"));
    let blocks = read_text(&get(&fox.book().unwrap().pages[0], None).1).unwrap();
    assert_eq!(get(&fox.lent(blocks[1].url.as_ref().unwrap()), None).1, [3; 9]);

    host.close_book();
    wait_for("the end of the book", || fox.book_number().is_none() && owl.book_number().is_none());
    host.close();
    std::fs::remove_dir_all(folder).ok();
}

fn video(url: String) -> Video {
    Video {
        id: String::new(),
        url,
        title: String::new(),
        preferred: false,
        headers: Default::default(),
        subtitles: Vec::new(),
        audio: Vec::new(),
        timestamps: Vec::new(),
    }
}

#[test]
fn nobody_waits_long_for_who_is_not_there() {
    let (folder, core) = core("away");
    let host = Party::new(&core, "7KQ2-M9X0".into(), true);
    host.watch(true);
    let (down, _heard) = unbounded_channel();
    let mut state = host.state.lock().unwrap();
    for (id, watching) in [(1, true), (2, false)] {
        state.members.push(Member { id, muted: false, watching, far: false, late: false });
        let who = SecretKey::generate().public();
        let guest = Guest { who, down: down.clone(), heard: 0, ready: (0, false), since: 0., counts: true };
        state.guests.insert(id, guest);
    }
    let video = video(String::new());
    let (title, label) = (String::new(), String::new());
    state.show = Some(Box::new(Show { number: 1, title, label, previous: false, next: false, video }));
    (state.scene, state.held_since, state.counts) = (Scene::open(1, 40.), 0., true);
    let late =
        |state: &State| state.members.iter().filter(|member| member.late).map(|member| member.id).collect::<Vec<_>>();
    let shows = |state: &mut State, id: u8, ready: bool, since: f64| {
        let guest = state.guests.get_mut(&id).unwrap();
        (guest.ready, guest.since) = ((state.scene.place, ready), since);
    };

    state.ready = (1, true);
    host.settle(&mut state, 1.);
    assert_eq!(late(&state), [1, 2]);
    host.settle(&mut state, ARRIVES + 1.);
    assert!(state.scene.held && late(&state) == [1], "the second is not on the screen");
    shows(&mut state, 1, true, 7.);
    assert!(host.settle(&mut state, 7.) && !state.scene.held && late(&state).is_empty());

    state.members[2].watching = true;
    shows(&mut state, 2, true, 10.);
    host.settle(&mut state, 11.);
    shows(&mut state, 2, false, 11.);
    host.settle(&mut state, 14.);
    assert!(!state.scene.held, "who comes back catches up alone");
    shows(&mut state, 2, true, 14.);
    host.settle(&mut state, 14. + STEADY + 1.);
    shows(&mut state, 2, false, 20.);
    host.settle(&mut state, 21.);
    assert!(!state.scene.held, "a hiccup");
    host.settle(&mut state, 22.);
    assert!(state.scene.held && late(&state) == [2]);

    state.ready = (state.scene.place, false);
    shows(&mut state, 1, true, 22.);
    shows(&mut state, 2, true, 22.);
    host.settle(&mut state, 23.);
    assert_eq!(late(&state), [0]);
    host.settle(&mut state, 22. + WAITS + 1.);
    assert!(!state.scene.held, "not even for the host");
    drop(state);
    std::fs::remove_dir_all(folder).ok();
}

#[test]
fn who_comes_back_on_another_line_is_still_the_same() {
    let (folder, core) = core("again");
    let host = Party::new(&core, "7KQ2-M9X0".into(), true);
    let table = Table::new(&core, &host);
    let (first, second, _lines) = RUNTIME.block_on(async {
        let endpoint = endpoint(SecretKey::generate(), true).await.unwrap();
        let mut ids = Vec::new();
        let mut lines = Vec::new();
        for _ in 0..2 {
            let line = endpoint.connect(table.place.clone(), ALPN).await.unwrap();
            let (mut send, mut recv) = line.open_bi().await.unwrap();
            wire::write(&mut send, &Up::Hello { token: table.token, was: None }).await.unwrap();
            let Down::Welcome(id) = wire::read(&mut recv).await.unwrap() else { panic!("no welcome") };
            ids.push(id);
            lines.push((line, send, recv));
        }
        lines[0].0.closed().await;
        (ids[0], ids[1], (endpoint, lines))
    });
    assert_eq!(first, second);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!((host.members().len(), host.lines.read().unwrap().len()), (2, 1));
    assert!(!host.news(&mut 0).contains(&format!("{} left", name(first))));
    host.close();
    std::fs::remove_dir_all(folder).ok();
}

#[test]
fn a_party_sees_the_same_picture() {
    let (folder, core) = core("same");
    let film: Vec<u8> = (0..3_000_000_u32).map(|n| (n.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
    let path = folder.join("film.mkv");
    std::fs::write(&path, &film).unwrap();
    let video = video(path.to_string_lossy().into_owned());

    let host = Party::new(&core, "7KQ2-M9X0".into(), true);
    let table = Table::new(&core, &host);
    let token = table.token;
    let (_, refused) = table.come([7; 32], 0.);
    let refused = RUNTIME.block_on(refused).unwrap().unwrap_err();
    assert_eq!(refused.to_string(), "This code is not right.");

    let (fox, _fox_visit) = table.come(token, 5000.);
    wait_for("the first guest", || fox.stage() == Stage::On);
    let (owl, owl_visit) = table.come(token, -300.);
    wait_for("the second guest", || owl.stage() == Stage::On);
    wait_for("everybody", || [&host, &fox, &owl].iter().all(|party| party.members().len() == 3));

    host.present("A film", "Episode 1", [false, true], &video, 40.).unwrap();
    wait_for("the film", || fox.show().is_some() && owl.show().is_some());
    let shared = fox.show().unwrap();
    assert_eq!((shared.title.as_str(), shared.label.as_str(), shared.next), ("A film", "Episode 1", true));
    let (head, body) = get(&shared.video.url, None);
    assert!(head.starts_with("HTTP/1.1 200") && body == film);
    let (head, body) = get(&shared.video.url, Some("bytes=1000000-1999999"));
    assert!(head.starts_with("HTTP/1.1 206") && body == film[1_000_000..2_000_000]);
    assert!(get(&format!("{}x", shared.video.url), None).0.starts_with("HTTP/1.1 404"));

    let mut seats = [Seat::new(&host, 1., 0.2), Seat::new(&fox, 1.001, 0.5), Seat::new(&owl, 0.999, 0.1)];
    let mut furthest = 0_f64;
    play(&mut seats, 14., |at, apart| furthest = if at > 9. { furthest.max(apart) } else { 0. });
    assert!(seats.iter().all(|seat| !seat.screen.paused && seat.screen.position > 45.));
    println!("furthest apart while playing: {:.1} ms", furthest * 1000.);
    assert!(furthest < 0.08, "{furthest} seconds apart");

    fox.act(Act::Pause(seats[1].screen.position));
    play(&mut seats, 2., |_, _| {});
    let stopped = seats[1].screen.position;
    println!("paused at {stopped}: {:?}", seats.iter().map(|seat| seat.screen.position).collect::<Vec<_>>());
    assert!(seats.iter().all(|seat| seat.screen.paused && (seat.screen.position - stopped).abs() < 0.07));

    owl.act(Act::Seek(900.));
    play(&mut seats, 2., |_, _| {});
    assert!(seats.iter().all(|seat| (seat.screen.position - 900.).abs() < 0.01));

    host.act(Act::Play);
    play(&mut seats, 2., |_, _| {});
    let now = seats[1].from;
    let stall = fox.own_now() - now;
    seats[1].screen.stall(stall, 3.);
    let mut held = false;
    play(&mut seats, 3., |_, _| held |= host.scene().held);
    assert!(held, "nobody waited");
    let mut furthest = 0_f64;
    play(&mut seats, 7., |at, apart| furthest = if at > 5. { furthest.max(apart) } else { 0. });
    assert!(furthest < 0.08 && !seats[1].screen.paused, "{furthest} seconds apart after waiting");

    let was = fox.me();
    let lost = fox.lines.read().unwrap()[0].1.clone();
    *fox.up.lock().unwrap() = None;
    fox.act(Act::Next);
    lost.close(VarInt::from_u32(0), b"lost");
    wait_for("the wish from before the line was lost", || host.wishes() == [Act::Next]);
    assert_eq!((fox.me(), host.members().len()), (was, 3));
    owl.close();
    RUNTIME.block_on(owl_visit).unwrap().unwrap();
    wait_for("the goodbye", || host.members().len() == 2);
    let mut seen = 0;
    assert!(host.news(&mut seen).contains(&"Owl left".to_owned()) && host.news(&mut seen).is_empty());
    host.close();
    wait_for("the end", || fox.over.load(Relaxed));
    std::fs::remove_dir_all(folder).ok();
}
