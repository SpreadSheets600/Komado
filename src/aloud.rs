use crate::core::Core;
use crate::downloads;
use crate::extensions::from_fastest;
use crate::model::{Block, Entry, Progress, Work, neighbour};
use crate::pages::novel::fetch_text;
use crate::voice::{Manner, Part, Voice, parts};
use anyhow::{Context as _, Result, bail};
use cpal::{
    FromSample, Sample, SampleFormat, SizedSample, StreamConfig,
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

struct Session {
    number: usize,
    work: Work,
    entries: Arc<Vec<Entry>>,
    ix: usize,
    clips: VecDeque<Clip>,
    at: usize,
    wanted: Option<usize>,
    from: usize,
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
        place: session.clips.front().map(|clip| (clip.block, clip.range.clone())),
        paused: session.paused.is_some(),
        sleep: session.sleep,
    })
}

pub fn is_on() -> bool {
    SESSION.lock().unwrap().is_some()
}

pub fn start(core: Core, work: Work, entries: Arc<Vec<Entry>>, ix: usize, block: usize) {
    let number = SESSIONS.fetch_add(1, Ordering::Relaxed) + 1;
    *SESSION.lock().unwrap() = Some(Session {
        number,
        work,
        entries,
        ix,
        clips: VecDeque::new(),
        at: 0,
        wanted: None,
        from: block,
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
        session.wanted = Some(if forward { part + 1 } else { part.saturating_sub(1) });
    });
}

pub fn again() {
    change(|session| {
        if let Some(clip) = session.clips.front() {
            session.wanted = Some(clip.part);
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

fn spoken_in(core: &Core, work: &Work) -> String {
    let link = work.link.as_ref();
    let lang = link.and_then(|link| {
        let extension = core.store.extension(&link.pkg).ok()?;
        extension.package.sources.iter().find(|source| source.id == link.source).map(|source| source.lang.clone())
    });
    lang.filter(|lang| !["", "all", "multi", "other"].contains(&lang.as_str())).unwrap_or_else(|| core.language())
}

fn read(core: &Core, number: usize) -> Result<()> {
    let Some((work, entries, mut ix)) =
        session(number).and_then(|held| held.as_ref().map(|now| (now.work.clone(), now.entries.clone(), now.ix)))
    else {
        return Ok(());
    };
    let voice = Voice::open(core, &spoken_in(core, &work))?;
    let mut speaker = Speaker::open()?;
    loop {
        let entry = &entries[ix];
        let blocks = text(core, &work, entry)?;
        let chapter = Chapter { core, work: &work, entry, number, blocks: blocks.len() };
        if !chapter.read(&voice, &parts(&blocks), &mut speaker)? {
            return Ok(());
        }
        core.finished(&work, &entries, ix);
        let Some(next) = neighbour(&entries, ix, true) else { return Ok(()) };
        ix = next;
        let Some(mut held) = session(number) else { return Ok(()) };
        let Some(now) = held.as_mut() else { return Ok(()) };
        now.ix = ix;
        now.from = 0;
        if now.sleep == Sleep::Chapter {
            now.sleep = Sleep::No;
            now.paused = Some(Instant::now());
        }
        drop(held);
        changed();
    }
}

struct Chapter<'a> {
    core: &'a Core,
    work: &'a Work,
    entry: &'a Entry,
    number: usize,
    blocks: usize,
}

impl Chapter<'_> {
    fn read(&self, voice: &Voice, parts: &[Part], speaker: &mut Speaker) -> Result<bool> {
        let mut next = None;
        let (mut marked, mut told) = (None, None);
        loop {
            if speaker.broken.load(Ordering::Relaxed) {
                *speaker = Speaker::open()?;
                again();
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
            let start = || parts.iter().position(|part| part.block >= now.from).unwrap_or(0);
            let at = now.wanted.take().or(next).unwrap_or_else(start);
            next = Some(at);
            let (block, paused) = (now.clips.front().map(|clip| clip.block), now.paused.is_some());
            let waiting: usize = now.clips.iter().map(|clip| clip.sound.len()).sum();
            let full = waiting.saturating_sub(now.at) as f32 > AHEAD * speaker.rate as f32;
            let part = parts.get(at);
            if part.is_none() && now.clips.is_empty() {
                drop(held);
                self.mark(self.blocks.saturating_sub(1), true);
                return Ok(true);
            }
            let news = block.is_some() && block != marked || told != Some(paused);
            match part {
                Some(part) if !full => {
                    drop(held);
                    if self.speak(voice, at, part, speaker.rate)? {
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

    fn speak(&self, voice: &Voice, at: usize, part: &Part, rate: u32) -> Result<bool> {
        let mut sound = voice.say(&part.text, &Manner::read(self.core), rate)?;
        sound.resize(sound.len() + (part.pause * rate as f32) as usize, 0.);
        let Some(mut held) = session(self.number) else { return Ok(false) };
        let Some(now) = held.as_mut().filter(|now| now.wanted.is_none()) else { return Ok(false) };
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
            total: self.blocks as f64,
            done,
        };
        if let Err(error) = self.core.store.set_progress(self.work, &progress) {
            log::error!("saving progress: {error}");
        }
    }
}

fn tell_system(now: Option<(&Work, &Entry, bool)>) {
    #[cfg(target_os = "android")]
    crate::android::reading(now.map(|(work, entry, paused)| (work.title.as_str(), entry.label(work.kind), paused)));
    #[cfg(not(target_os = "android"))]
    let _ = now;
}

struct Speaker {
    _stream: cpal::Stream,
    rate: u32,
    broken: Arc<AtomicBool>,
}

impl Speaker {
    fn open() -> Result<Self> {
        let device = cpal::default_host().default_output_device().context("There is no speaker.")?;
        let offer = device.default_output_config().context("The speaker does not work.")?;
        let config = offer.config();
        let (stream, broken) = match offer.sample_format() {
            SampleFormat::F32 => play::<f32>(&device, config)?,
            SampleFormat::I16 => play::<i16>(&device, config)?,
            SampleFormat::I32 => play::<i32>(&device, config)?,
            SampleFormat::U16 => play::<u16>(&device, config)?,
            format => bail!("A speaker with {format} sound cannot be used."),
        };
        Ok(Self { _stream: stream, rate: offer.sample_rate(), broken })
    }
}

fn play<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
) -> Result<(cpal::Stream, Arc<AtomicBool>)> {
    let broken = Arc::new(AtomicBool::new(false));
    let trouble = broken.clone();
    let channels = usize::from(config.channels);
    let fill = move |out: &mut [T], _: &_| {
        out.fill(T::EQUILIBRIUM);
        let mut held = SESSION.lock().unwrap();
        let Some(now) = held.as_mut().filter(|now| now.paused.is_none()) else { return };
        let mut turned = false;
        for frame in out.chunks_mut(channels) {
            while now.clips.front().is_some_and(|clip| now.at >= clip.sound.len()) {
                now.clips.pop_front();
                now.at = 0;
                turned = true;
            }
            let Some(clip) = now.clips.front() else { break };
            frame.fill(T::from_sample(clip.sound[now.at]));
            now.at += 1;
        }
        drop(held);
        if turned {
            changed();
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
