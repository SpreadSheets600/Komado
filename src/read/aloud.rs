use crate::core::Core;
use crate::library::downloads;
use crate::library::model::{Block, BlockKind, Entry, Progress, Run, Work, neighbour};
use crate::pages::novel::fetch_text;
use crate::read::voice::{Manner, Part, Voice, parts};
use crate::sources::extensions::from_fastest;
use anyhow::{Context as _, Result, bail};
use cpal::{
    BufferSize, FromSample, SampleFormat, SizedSample, StreamConfig, SupportedBufferSize,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use futures::executor::block_on;
use std::{
    collections::VecDeque,
    ops::Range,
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

const AHEAD: f32 = 25.;
const LOOK: Duration = Duration::from_millis(200);
const LEFT_ALONE: Duration = Duration::from_secs(600);
const FADE: f32 = 0.004;
const SAMPLE: &str = "She stopped at the door and listened. “Is anybody there?” Nobody answered, and that was worse.";

struct Clip {
    part: usize,
    block: usize,
    range: Range<usize>,
    sound: Vec<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sleep {
    No,
    At(Instant),
    Chapter,
}

enum Wanted {
    Part(usize),
    Place(usize, usize),
}

struct Session {
    number: usize,
    work: Work,
    entries: Arc<Vec<Entry>>,
    ix: usize,
    clips: VecDeque<Clip>,
    at: usize,
    wanted: Option<Wanted>,
    target: Option<(usize, Range<usize>)>,
    from: (usize, usize),
    paused: Option<Instant>,
    sleep: Sleep,
}

#[derive(Clone)]
pub struct Now {
    pub work: Work,
    pub entries: Arc<Vec<Entry>>,
    pub ix: usize,
    pub place: Option<(usize, Range<usize>)>,
    pub paused: bool,
    pub sleep: Sleep,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);
static BELL: Condvar = Condvar::new();
static VERSION: AtomicUsize = AtomicUsize::new(0);
static SESSIONS: AtomicUsize = AtomicUsize::new(0);
static TROUBLE: Mutex<Option<String>> = Mutex::new(None);

pub fn version() -> usize {
    VERSION.load(Ordering::Relaxed)
}

fn changed() {
    VERSION.fetch_add(1, Ordering::Relaxed);
    BELL.notify_all();
}

pub fn trouble() -> Option<String> {
    TROUBLE.lock().unwrap().take()
}

pub fn now() -> Option<Now> {
    let session = SESSION.lock().unwrap();
    let session = session.as_ref()?;
    Some(Now {
        work: session.work.clone(),
        entries: session.entries.clone(),
        ix: session.ix,
        place: session.place(),
        paused: session.paused.is_some(),
        sleep: session.sleep,
    })
}

impl Session {
    fn place(&self) -> Option<(usize, Range<usize>)> {
        self.target.clone().or_else(|| self.clips.front().map(|clip| (clip.block, clip.range.clone())))
    }
}

pub fn is_on() -> bool {
    SESSION.lock().unwrap().is_some()
}

pub fn start(core: Core, work: Work, entries: Arc<Vec<Entry>>, ix: usize, from: (usize, usize)) {
    let number = SESSIONS.fetch_add(1, Ordering::Relaxed) + 1;
    *SESSION.lock().unwrap() = Some(Session {
        number,
        work,
        entries,
        ix,
        clips: VecDeque::new(),
        at: 0,
        wanted: None,
        target: None,
        from,
        paused: None,
        sleep: Sleep::No,
    });
    changed();
    std::thread::spawn(move || {
        let read = read(&core, number);
        let mut session = SESSION.lock().unwrap();
        if session.as_ref().is_some_and(|session| session.number == number) {
            *session = None;
            if let Err(error) = read {
                *TROUBLE.lock().unwrap() = Some(error.to_string());
            }
        }
        let over = session.is_none();
        drop(session);
        if over {
            tell_system(None);
        }
        changed();
    });
}

fn change(act: impl FnOnce(&mut Session)) {
    if let Some(session) = SESSION.lock().unwrap().as_mut() {
        act(session);
    }
    changed();
}

pub fn stop() {
    *SESSION.lock().unwrap() = None;
    tell_system(None);
    changed();
}

pub fn pause(on: bool) {
    change(|session| {
        if session.paused.is_some() != on {
            session.paused = on.then(Instant::now);
        }
    });
}

pub fn toggle() {
    change(|session| session.paused = if session.paused.is_some() { None } else { Some(Instant::now()) });
}

pub fn skip(forward: bool) {
    change(|session| {
        let Some(part) = session.clips.front().map(|clip| clip.part) else { return };
        session.at = 0;
        if forward && session.clips.len() > 1 {
            session.clips.pop_front();
            return;
        }
        session.clips.clear();
        session.wanted = Some(Wanted::Part(if forward { part + 1 } else { part.saturating_sub(1) }));
    });
}

pub fn go_to(block: usize, sentence: Range<usize>) {
    change(|session| {
        session.clips.clear();
        session.at = 0;
        session.wanted = Some(Wanted::Place(block, sentence.start));
        session.target = Some((block, sentence));
        session.paused = None;
    });
}

pub fn again() {
    change(|session| {
        if let Some(clip) = session.clips.front() {
            session.wanted = Some(Wanted::Part(clip.part));
            session.clips.clear();
            session.at = 0;
        }
    });
}

pub fn sleep(when: Sleep) {
    change(|session| session.sleep = when);
}

fn session(number: usize) -> Option<MutexGuard<'static, Option<Session>>> {
    let session = SESSION.lock().unwrap();
    session.as_ref().is_some_and(|session| session.number == number).then_some(session)
}

fn text(core: &Core, work: &Work, entry: &Entry) -> Result<Vec<Block>> {
    if let Some(blocks) = downloads::text(core, work, entry).or_else(|| core.texts.take(work, entry)) {
        core.texts.keep(work, entry, blocks.clone());
        return Ok(blocks);
    }
    let ask = async |work: &Work, entry: &Entry| fetch_text(core, work, entry).await;
    let blocks = block_on(from_fastest(core, work, entry, ask))?;
    core.texts.keep(work, entry, blocks.clone());
    Ok(blocks)
}

pub fn spoken_in(core: &Core, work: &Work) -> String {
    let link = work.link.as_ref();
    let lang = link.and_then(|link| {
        let extension = core.store.extension(&link.pkg).ok()?;
        extension.sources.iter().find(|source| source.id == link.source).map(|source| source.lang.clone())
    });
    lang.filter(|lang| !["", "all", "multi", "other"].contains(&lang.as_str())).unwrap_or_else(|| core.language())
}

fn read(core: &Core, number: usize) -> Result<()> {
    let Some((work, entries, mut ix)) =
        session(number).and_then(|held| held.as_ref().map(|now| (now.work.clone(), now.entries.clone(), now.ix)))
    else {
        return Ok(());
    };
    let lang = spoken_in(core, &work);
    let mut voice = Voice::open(core, &lang)?;
    let mut speaker = Speaker::open(from_session)?;
    loop {
        let entry = &entries[ix];
        let blocks = text(core, &work, entry)?;
        let chapter = Chapter { core, work: &work, entry, number, lang: &lang, blocks: &blocks };
        if !chapter.read(&mut voice, &mut speaker)? {
            return Ok(());
        }
        core.finished(&work, &entries, ix);
        let Some(next) = neighbour(&entries, ix, true) else { return Ok(()) };
        ix = next;
        let Some(mut held) = session(number) else { return Ok(()) };
        let Some(now) = held.as_mut() else { return Ok(()) };
        now.ix = ix;
        now.from = (0, 0);
        if now.sleep == Sleep::Chapter {
            now.sleep = Sleep::No;
            now.paused = Some(Instant::now());
        }
        drop(held);
        changed();
    }
}

fn part_at(parts: &[Part], place: (usize, usize)) -> usize {
    let after = parts.iter().position(|part| (part.block, part.range.end) > place);
    after.unwrap_or(parts.len().saturating_sub(1))
}

struct Chapter<'a> {
    core: &'a Core,
    work: &'a Work,
    entry: &'a Entry,
    number: usize,
    lang: &'a str,
    blocks: &'a [Block],
}

impl Chapter<'_> {
    fn read(&self, voice: &mut Voice, speaker: &mut Speaker) -> Result<bool> {
        let mut next = None;
        let (mut marked, mut told) = (None, None);
        let mut two = Manner::read(self.core, voice.model).has_two();
        let mut parts = parts(self.blocks, two);
        loop {
            if speaker.broken.load(Ordering::Relaxed) {
                *speaker = reopened()?;
                again();
            }
            if !voice.is_wanted(self.core) {
                *voice = Voice::open(self.core, self.lang)?;
                again();
            }
            let manner = Manner::read(self.core, voice.model);
            if manner.has_two() != two {
                two = manner.has_two();
                parts = crate::read::voice::parts(self.blocks, two);
                next = None;
                change(|now| {
                    let place = now.place().map(|(block, range)| (block, range.start));
                    now.from = place.or(marked.map(|block| (block, 0))).unwrap_or(now.from);
                    now.wanted = None;
                    now.clips.clear();
                    now.at = 0;
                });
            }
            let Some(mut held) = session(self.number) else { return Ok(false) };
            let Some(now) = held.as_mut() else { return Ok(false) };
            if let Sleep::At(when) = now.sleep
                && when <= Instant::now()
            {
                now.sleep = Sleep::No;
                now.paused = Some(Instant::now());
                changed();
            }
            if now.paused.is_some_and(|since| since.elapsed() > LEFT_ALONE) {
                return Ok(false);
            }
            let at = match now.wanted.take() {
                Some(Wanted::Part(part)) => part,
                Some(Wanted::Place(block, start)) => part_at(&parts, (block, start)),
                None => next.unwrap_or_else(|| part_at(&parts, now.from)),
            };
            next = Some(at);
            let (block, paused) = (now.clips.front().map(|clip| clip.block), now.paused.is_some());
            let waiting: usize = now.clips.iter().map(|clip| clip.sound.len()).sum();
            let full = waiting.saturating_sub(now.at) as f32 > AHEAD * speaker.rate as f32;
            let part = parts.get(at);
            if part.is_none() && now.clips.is_empty() {
                drop(held);
                self.mark(self.blocks.len().saturating_sub(1), true);
                return Ok(true);
            }
            let news = block.is_some() && block != marked || told != Some(paused);
            match part {
                Some(part) if !full => {
                    drop(held);
                    if self.speak(voice, &manner, at, part, speaker.rate)? {
                        next = Some(at + 1);
                    }
                }
                _ if news => drop(held),
                _ => drop(BELL.wait_timeout(held, LOOK).unwrap()),
            }
            if let Some(block) = block.filter(|_| block != marked) {
                marked = Some(block);
                self.mark(block, false);
            }
            if told != Some(paused) {
                told = Some(paused);
                tell_system(Some((self.work, self.entry, paused)));
            }
        }
    }

    fn speak(&self, voice: &Voice, manner: &Manner, at: usize, part: &Part, rate: u32) -> Result<bool> {
        let sound = voice.say(part, manner, rate)?;
        let Some(mut held) = session(self.number) else { return Ok(false) };
        let Some(now) = held.as_mut().filter(|now| now.wanted.is_none()) else { return Ok(false) };
        now.target = None;
        now.clips.push_back(Clip { part: at, block: part.block, range: part.range.clone(), sound });
        drop(held);
        changed();
        Ok(true)
    }

    fn mark(&self, block: usize, done: bool) {
        let progress = Progress {
            entry: self.entry.key(),
            label: self.entry.label(self.work.kind),
            position: (block + 1) as f64,
            total: self.blocks.len() as f64,
            done,
        };
        if let Err(error) = self.core.store.set_progress(self.work, &progress) {
            log::error!("saving progress: {error}");
        }
    }
}

fn tell_system(now: Option<(&Work, &Entry, bool)>) {
    #[cfg(target_os = "android")]
    crate::system::android::reading(
        now.map(|(work, entry, paused)| (work.title.as_str(), entry.label(work.kind), paused)),
    );
    #[cfg(not(target_os = "android"))]
    let _ = now;
}

pub fn sample(core: &Core) -> Result<()> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let Ok(_held) = ONE_AT_A_TIME.try_lock() else { return Ok(()) };
    pause(true);
    let voice = Voice::open(core, "en")?;
    let manner = Manner::read(core, voice.model);
    let sound = Arc::new(Mutex::new(VecDeque::<f32>::new()));
    let from = sound.clone();
    let speaker = Speaker::open(move |block: &mut [f32]| {
        let mut sound = from.lock().unwrap();
        let count = block.len().min(sound.len());
        block.iter_mut().zip(sound.drain(..count)).for_each(|(to, sample)| *to = sample);
        count
    })?;
    let runs = vec![Run { text: SAMPLE.into(), bold: false, italic: false }];
    let block = Block { kind: BlockKind::Text, runs, url: None };
    let mut all = Vec::new();
    for part in parts(&[block], manner.has_two()) {
        all.extend(voice.say(&part, &manner, speaker.rate)?);
    }
    let long = Duration::from_secs_f32(all.len() as f32 / speaker.rate as f32);
    sound.lock().unwrap().extend(all);
    std::thread::sleep(long + Duration::from_millis(400));
    Ok(())
}

struct Speaker {
    _stream: cpal::Stream,
    rate: u32,
    broken: Arc<AtomicBool>,
}

impl Speaker {
    fn open(source: impl FnMut(&mut [f32]) -> usize + Clone + Send + 'static) -> Result<Self> {
        let device = cpal::default_host().default_output_device().context("There is no speaker.")?;
        let offer = device.default_output_config().context("The speaker does not work.")?;
        let rate = offer.sample_rate();
        let calm = match offer.buffer_size() {
            SupportedBufferSize::Range { max, .. } if cfg!(target_os = "macos") => (rate * 3 / 20).min(*max),
            _ => rate * 3 / 20,
        };
        let play = |config: StreamConfig| match offer.sample_format() {
            SampleFormat::F32 => play::<f32>(&device, config, source.clone()),
            SampleFormat::I16 => play::<i16>(&device, config, source.clone()),
            SampleFormat::I32 => play::<i32>(&device, config, source.clone()),
            SampleFormat::U16 => play::<u16>(&device, config, source.clone()),
            format => bail!("A speaker with {format} sound cannot be used."),
        };
        let calmly = StreamConfig { buffer_size: BufferSize::Fixed(calm), ..offer.config() };
        let (stream, broken) = play(calmly).or_else(|error| {
            log::info!("sound in small pieces: {error}");
            play(offer.config())
        })?;
        Ok(Self { _stream: stream, rate, broken })
    }
}

fn reopened() -> Result<Speaker> {
    for _ in 0..3 {
        match Speaker::open(from_session) {
            Ok(speaker) => return Ok(speaker),
            Err(error) => log::info!("no speaker yet: {error:#}"),
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    Speaker::open(from_session)
}

fn from_session(block: &mut [f32]) -> usize {
    let mut held = SESSION.lock().unwrap();
    let Some(now) = held.as_mut().filter(|now| now.paused.is_none()) else { return 0 };
    let (mut turned, mut count) = (false, 0);
    for sample in block {
        while now.clips.front().is_some_and(|clip| now.at >= clip.sound.len()) {
            now.clips.pop_front();
            now.at = 0;
            turned = true;
        }
        let Some(clip) = now.clips.front() else { break };
        *sample = clip.sound[now.at];
        now.at += 1;
        count += 1;
    }
    drop(held);
    if turned {
        changed();
    }
    count
}

fn play<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    mut source: impl FnMut(&mut [f32]) -> usize + Send + 'static,
) -> Result<(cpal::Stream, Arc<AtomicBool>)> {
    let broken = Arc::new(AtomicBool::new(false));
    let trouble = broken.clone();
    let channels = usize::from(config.channels);
    let step = 1. / (FADE * config.sample_rate as f32);
    let (mut block, mut level, mut last) = (Vec::<f32>::new(), 0_f32, 0_f32);
    let fill = move |out: &mut [T], _: &_| {
        block.clear();
        block.resize(out.len() / channels, 0.);
        let count = source(&mut block);
        for (at, frame) in out.chunks_mut(channels).enumerate() {
            if at < count {
                level = (level + step).min(1.);
                last = block[at] * level;
            } else {
                level = 0.;
                last *= 1. - step;
            }
            frame.fill(T::from_sample(last));
        }
    };
    let failed = move |error: cpal::Error| {
        if matches!(error.kind(), cpal::ErrorKind::DeviceNotAvailable | cpal::ErrorKind::StreamInvalidated) {
            trouble.store(true, Ordering::Relaxed);
        }
        log::info!("sound: {error}");
    };
    let stream = device.build_output_stream(config, fill, failed, None)?;
    stream.play()?;
    Ok((stream, broken))
}
