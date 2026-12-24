use anyhow::{Context, Result, bail};
use cpal::{
    BufferSize, ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig, SupportedStreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use opus::{Application, Bitrate, Channels, Decoder, Encoder};
use sonora::{
    AudioProcessing, Config, StreamConfig as Format,
    config::{AdaptiveDigital, EchoCanceller, GainController2, MaxProcessingRate, NoiseSuppression, Pipeline},
};
use std::{
    collections::{BTreeMap, HashMap, VecDeque, hash_map::Entry},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
        mpsc,
    },
    time::Duration,
};

const RATE: u32 = 48_000;
const BLOCK: usize = 480;
const FRAME: usize = 960;
const HEAD_START: usize = 3;
const FURTHEST_BEHIND: usize = 9;
const MOST_LOST: usize = 5;
const PAUSE: Duration = Duration::from_secs(2);
const SPEAKS: f32 = 0.04;
const TRAILS: u32 = 25;

struct Voice {
    decoder: Decoder,
    packets: BTreeMap<u32, Vec<u8>>,
    next: Option<u32>,
    lost: usize,
    ready: VecDeque<f32>,
    level: f32,
}

impl Voice {
    fn new() -> Result<Self> {
        Ok(Self {
            decoder: Decoder::new(RATE, Channels::Mono)?,
            packets: BTreeMap::new(),
            next: None,
            lost: 0,
            ready: VecDeque::new(),
            level: 0.,
        })
    }

    fn hear(&mut self, number: u32, sound: &[u8]) {
        if self.next.is_none_or(|next| number >= next) {
            self.packets.insert(number, sound.to_vec());
        }
        while self.packets.len() > FURTHEST_BEHIND {
            self.packets.pop_first();
            self.next = self.packets.keys().next().copied();
        }
    }

    fn decode(&mut self) -> Option<()> {
        let next = match self.next {
            Some(next) => next,
            None if self.packets.len() < HEAD_START => return None,
            None => *self.packets.keys().next()?,
        };
        let mut sound = [0.; FRAME];
        let decoded = if let Some(packet) = self.packets.remove(&next) {
            self.lost = 0;
            self.decoder.decode_float(&packet, &mut sound, false)
        } else {
            self.lost += 1;
            if self.lost > MOST_LOST {
                self.lost = 0;
                self.next = None;
                return None;
            }
            match next.checked_add(1).and_then(|after| self.packets.get(&after)) {
                Some(after) => self.decoder.decode_float(after, &mut sound, true),
                None => self.decoder.decode_float(&[], &mut sound, false),
            }
        };
        self.next = next.checked_add(1);
        self.ready.extend(&sound[..decoded.unwrap_or(FRAME)]);
        Some(())
    }

    fn add_to(&mut self, block: &mut Block) {
        while self.ready.len() < BLOCK && self.decode().is_some() {}
        let mut heard = [0.; BLOCK];
        let ready = self.ready.len().min(BLOCK);
        for (sample, ready) in heard.iter_mut().zip(self.ready.drain(..ready)) {
            *sample = ready;
        }
        self.level = follow(self.level, &heard);
        for (sample, heard) in block.iter_mut().zip(heard) {
            *sample += heard;
        }
    }
}

fn follow(before: f32, block: &[f32]) -> f32 {
    let loudness = (block.iter().map(|sample| sample * sample).sum::<f32>() / block.len() as f32).sqrt();
    let level = (loudness * 6.).min(1.);
    if level > before { level } else { before * 0.85 + level * 0.15 }
}

type Block = [f32; BLOCK];

#[derive(Default)]
pub struct Mixer(Mutex<HashMap<u8, Voice>>);

impl Mixer {
    pub fn listen_to(&self, people: &[u8]) {
        self.0.lock().unwrap().retain(|id, _| people.contains(id));
    }

    pub fn hear(&self, from: u8, packet: &[u8]) {
        let Some((number, sound)) = packet.split_first_chunk() else { return };
        let mut voices = self.0.lock().unwrap();
        let voice = match voices.entry(from) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(new) => match Voice::new() {
                Ok(voice) => new.insert(voice),
                Err(error) => return log::warn!("a voice cannot be played: {error}"),
            },
        };
        voice.hear(u32::from_be_bytes(*number), sound);
    }

    pub fn speaks(&self, id: u8) -> bool {
        self.0.lock().unwrap().get(&id).is_some_and(|voice| voice.level > SPEAKS)
    }

    fn mix(&self) -> Block {
        let mut block = [0.; BLOCK];
        for voice in self.0.lock().unwrap().values_mut() {
            voice.add_to(&mut block);
        }
        block.map(|sample| sample.clamp(-1., 1.))
    }
}

struct Talker {
    encoder: Encoder,
    waiting: Vec<f32>,
    number: u32,
    quiet: u32,
}

impl Talker {
    fn new() -> Result<Self> {
        let mut encoder = Encoder::new(RATE, Channels::Mono, Application::Voip)?;
        encoder.set_bitrate(Bitrate::Bits(48_000))?;
        encoder.set_inband_fec(true)?;
        encoder.set_packet_loss_perc(5)?;
        Ok(Self { encoder, waiting: Vec::with_capacity(FRAME), number: 0, quiet: TRAILS })
    }

    fn say(&mut self, sound: &[f32], speaks: bool, mut send: impl FnMut(&[u8])) {
        for sample in sound {
            self.waiting.push(*sample);
            if self.waiting.len() < FRAME {
                continue;
            }
            self.quiet = if speaks { 0 } else { self.quiet.saturating_add(1) };
            let mut packet = [0; 1000];
            packet[..4].copy_from_slice(&self.number.to_be_bytes());
            let length = self.encoder.encode_float(&self.waiting, &mut packet[4..]);
            self.waiting.clear();
            self.number = self.number.wrapping_add(1);
            if let Ok(length) = length
                && self.quiet < TRAILS
            {
                send(&packet[..4 + length]);
            }
        }
    }
}

#[derive(Default)]
struct Mic {
    muted: AtomicBool,
    level: AtomicU32,
}

enum Wake {
    Broken,
    #[cfg(target_os = "android")]
    Again,
    Stop,
}

pub struct Sound {
    mic: Arc<Mic>,
    wake: mpsc::Sender<Wake>,
}

pub type Sending = Arc<dyn Fn(&[u8]) + Send + Sync>;

impl Sound {
    pub fn start(mixer: Arc<Mixer>, send: Sending, problem: impl Fn(String) + Send + 'static) -> Result<Self> {
        let mic = Arc::new(Mic::default());
        let (wake, woken) = mpsc::channel();
        let (hears, again) = (mic.clone(), wake.clone());
        std::thread::Builder::new().name("party-sound".into()).spawn(move || {
            loop {
                let cleaner = Arc::new(Mutex::new(cleaner()));
                let speaker = speaker(mixer.clone(), cleaner.clone(), again.clone());
                let microphone = microphone(hears.clone(), cleaner, send.clone(), again.clone());
                if let Err(error) = &speaker {
                    problem(format!("You cannot hear anyone. {error:#}"));
                }
                if let Err(error) = &microphone {
                    problem(format!("Nobody can hear you. {error:#}"));
                }
                let woke = woken.recv();
                drop((speaker, microphone));
                match woke {
                    Ok(Wake::Broken) => std::thread::sleep(PAUSE),
                    #[cfg(target_os = "android")]
                    Ok(Wake::Again) => {}
                    Ok(Wake::Stop) | Err(_) => return,
                }
                while let Ok(wake) = woken.try_recv() {
                    if matches!(wake, Wake::Stop) {
                        return;
                    }
                }
            }
        })?;
        Ok(Self { mic, wake })
    }

    #[cfg(target_os = "android")]
    pub fn again(&self) {
        self.wake.send(Wake::Again).ok();
    }

    pub fn mute(&self, muted: bool) {
        self.mic.muted.store(muted, Relaxed);
    }

    pub fn speaks(&self) -> bool {
        f32::from_bits(self.mic.level.load(Relaxed)) > SPEAKS
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        self.wake.send(Wake::Stop).ok();
    }
}

fn cleaner() -> AudioProcessing {
    let config = Config {
        pipeline: Pipeline {
            maximum_internal_processing_rate: MaxProcessingRate::Rate48kHz,
            multi_channel_render: false,
            ..Default::default()
        },
        echo_canceller: Some(EchoCanceller::default()),
        noise_suppression: Some(NoiseSuppression::default()),
        gain_controller2: Some(GainController2 {
            adaptive_digital: Some(AdaptiveDigital::default()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let one = Format::new(RATE, 1);
    AudioProcessing::builder().config(config).capture_config(one).render_config(one).build()
}

fn agreed(offer: SupportedStreamConfig) -> Result<(SampleFormat, StreamConfig)> {
    if !offer.sample_rate().is_multiple_of(100) {
        bail!("A sound device with {} Hz cannot be used.", offer.sample_rate());
    }
    let config =
        StreamConfig { channels: offer.channels(), sample_rate: offer.sample_rate(), buffer_size: BufferSize::Default };
    Ok((offer.sample_format(), config))
}

fn on_trouble(again: mpsc::Sender<Wake>) -> impl FnMut(cpal::Error) + Send + 'static {
    move |error| match error.kind() {
        ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated => drop(again.send(Wake::Broken)),
        _ => log::info!("sound: {error}"),
    }
}

fn speaker(mixer: Arc<Mixer>, cleaner: Arc<Mutex<AudioProcessing>>, again: mpsc::Sender<Wake>) -> Result<cpal::Stream> {
    let device = cpal::default_host().default_output_device().context("There is no speaker.")?;
    let (format, config) = agreed(device.default_output_config().context("The speaker does not work.")?)?;
    match format {
        SampleFormat::F32 => play::<f32>(&device, config, mixer, cleaner, again),
        SampleFormat::I16 => play::<i16>(&device, config, mixer, cleaner, again),
        SampleFormat::I32 => play::<i32>(&device, config, mixer, cleaner, again),
        SampleFormat::U16 => play::<u16>(&device, config, mixer, cleaner, again),
        format => bail!("A speaker with {format} sound cannot be used."),
    }
}

fn play<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    mixer: Arc<Mixer>,
    cleaner: Arc<Mutex<AudioProcessing>>,
    again: mpsc::Sender<Wake>,
) -> Result<cpal::Stream> {
    let (ours, theirs) = (Format::new(RATE, 1), Format::new(config.sample_rate, 1));
    let channels = usize::from(config.channels);
    let mut block = vec![0.; theirs.num_frames()];
    let mut at = block.len();
    let fill = move |out: &mut [T], _: &_| {
        for frame in out.chunks_mut(channels) {
            if at == block.len() {
                let mixed = mixer.mix();
                let mut cleaner = cleaner.lock().unwrap();
                if cleaner.process_render_f32_with_config(&[&mixed], &ours, &theirs, &mut [&mut block]).is_err() {
                    block.fill(0.);
                }
                at = 0;
            }
            frame.fill(T::from_sample(block[at]));
            at += 1;
        }
    };
    let stream = device.build_output_stream(config, fill, on_trouble(again), None)?;
    stream.play()?;
    Ok(stream)
}

fn microphone(
    mic: Arc<Mic>,
    cleaner: Arc<Mutex<AudioProcessing>>,
    send: Sending,
    again: mpsc::Sender<Wake>,
) -> Result<cpal::Stream> {
    let device = cpal::default_host().default_input_device().context("There is no microphone.")?;
    let (format, config) = agreed(device.default_input_config().context("The microphone does not work.")?)?;
    match format {
        SampleFormat::F32 => record::<f32>(&device, config, mic, cleaner, send, again),
        SampleFormat::I16 => record::<i16>(&device, config, mic, cleaner, send, again),
        SampleFormat::I32 => record::<i32>(&device, config, mic, cleaner, send, again),
        SampleFormat::U16 => record::<u16>(&device, config, mic, cleaner, send, again),
        format => bail!("A microphone with {format} sound cannot be used."),
    }
}

fn record<T: SizedSample>(
    device: &cpal::Device,
    config: StreamConfig,
    mic: Arc<Mic>,
    cleaner: Arc<Mutex<AudioProcessing>>,
    send: Sending,
    again: mpsc::Sender<Wake>,
) -> Result<cpal::Stream>
where
    f32: FromSample<T>,
{
    let (theirs, ours) = (Format::new(config.sample_rate, 1), Format::new(RATE, 1));
    let channels = usize::from(config.channels);
    let mut talker = Talker::new()?;
    let mut block = Vec::with_capacity(theirs.num_frames());
    let take = move |sound: &[T], _: &_| {
        for frame in sound.chunks(channels) {
            block.push(frame.iter().map(|sample| sample.to_sample::<f32>()).sum::<f32>() / channels as f32);
            if block.len() < theirs.num_frames() {
                continue;
            }
            let mut clean = [0.; BLOCK];
            let cleaned =
                cleaner.lock().unwrap().process_capture_f32_with_config(&[&block], &theirs, &ours, &mut [&mut clean]);
            block.clear();
            if cleaned.is_err() || mic.muted.load(Relaxed) {
                clean.fill(0.);
            }
            let level = follow(f32::from_bits(mic.level.load(Relaxed)), &clean);
            mic.level.store(level.to_bits(), Relaxed);
            talker.say(&clean, level > SPEAKS, |packet| send(packet));
        }
    };
    let stream = device.build_input_stream(config, take, on_trouble(again), None)?;
    stream.play()?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_survives_a_bad_network() {
        let mixer = Mixer::default();
        let mut talker = Talker::new().unwrap();
        let mut packets = Vec::new();
        for block in 0..400 {
            let tone: Vec<_> = (0..BLOCK).map(|n| ((block * BLOCK + n) as f32 * 0.0576).sin() * 0.3).collect();
            talker.say(&tone, true, |packet| packets.push(packet.to_vec()));
        }
        assert_eq!(packets.len(), 200);
        packets.chunks_mut(2).for_each(|pair| pair.reverse());

        let (mut quietest, mut loudest) = (f32::MAX, 0_f32);
        for (n, pair) in packets.chunks(2).enumerate() {
            for (m, packet) in pair.iter().enumerate() {
                if (n * 2 + m) % 17 != 3 {
                    mixer.hear(1, packet);
                }
            }
            for _ in 0..4 {
                let block = mixer.mix();
                let loudness = (block.iter().map(|sample| sample * sample).sum::<f32>() / BLOCK as f32).sqrt();
                if n > 5 {
                    quietest = quietest.min(loudness);
                    loudest = loudest.max(loudness);
                }
            }
        }
        assert!(quietest > 0.05 && loudest < 0.4, "between {quietest} and {loudest}");
        assert!(mixer.speaks(1));

        mixer.hear(1, &[0, 0]);
        mixer.hear(1, &[0, 0, 0, 0, 1, 2, 3]);
        mixer.hear(1, &[255, 255, 255, 255, 1, 2, 3]);
        for _ in 0..40 {
            mixer.mix();
        }
        assert!(!mixer.speaks(1));
    }

    #[test]
    fn someone_far_behind_catches_up() {
        let mixer = Mixer::default();
        for number in 0..500_u32 {
            mixer.hear(1, &number.to_be_bytes());
        }
        assert!(mixer.0.lock().unwrap()[&1].packets.len() <= FURTHEST_BEHIND);
    }
}
