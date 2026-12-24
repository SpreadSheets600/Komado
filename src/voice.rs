use crate::core::Core;
use crate::model::{Block, BlockKind};
use anyhow::{Context as _, Result, ensure};
use sha2::{Digest, Sha256};
use sherpa_onnx::{
    GenerationConfig, LinearResampler, OfflineTts, OfflineTtsConfig, OfflineTtsModelConfig,
    OfflineTtsSupertonicModelConfig,
};
use std::{
    fs,
    io::{Read, Write},
    ops::Range,
    path::PathBuf,
    sync::Mutex,
    time::Duration,
};
use unicode_segmentation::UnicodeSegmentation;

const FROM: &str = "https://huggingface.co/csukuangfj2/sherpa-onnx-supertonic-3-tts-int8-2026-05-11/resolve/cca5a0e6c96e1d2c720986bf7e75fcc81dee3ae4";
const FILES: [(&str, u64, &str); 7] = [
    ("duration_predictor.int8.onnx", 3_700_147, "c3eb91414d5ff8a7a239b7fe9e34e7e2bf8a8140d8375ffb14718b1c639325db"),
    ("text_encoder.int8.onnx", 36_416_150, "c7befd5ea8c3119769e8a6c1486c4edc6a3bc8365c67621c881bbb774b9902ff"),
    ("vector_estimator.int8.onnx", 78_400_833, "20cd86fa5c6effedfda0e7cffe5b0569ca401c440a0c3a1d72bf39286c0db3fd"),
    ("vocoder.int8.onnx", 25_991_073, "e923d60f53f95eb1ce235f1dc33ec56d9c057823c96fa6f8acf98f32b0da6152"),
    ("tts.json", 8_253, "42078d3aef1cd43ab43021f3c54f47d2d75ceb4e75f627f118890128b06a0d09"),
    ("unicode_indexer.bin", 262_144, "8402ca48e5189a8950138580b0fff64db6f072f24ac07cd54ba8b2fbb9883b30"),
    ("voice.bin", 517_168, "67d5209b0ee8ce6c74105ffbe12fe6a7628aea3b4ba2fcb308a4a67938a93ce8"),
];
const LANGUAGES: &[&str] = &[
    "en", "ko", "ja", "ar", "bg", "cs", "da", "de", "el", "es", "et", "fi", "fr", "hi", "hr", "hu", "id", "it", "lt",
    "lv", "nl", "pl", "pt", "ro", "ru", "sk", "sl", "sv", "tr", "uk", "vi",
];
pub const WHO: &str = "voice.who";
pub const SPEED: &str = "voice.speed";
pub const PEOPLE: &[(&str, &str)] = &[
    ("0", "Hana, a woman"),
    ("1", "Mei, a woman"),
    ("2", "Yuki, a woman"),
    ("3", "Rin, a woman"),
    ("4", "Sora, a woman"),
    ("5", "Kai, a man"),
    ("6", "Daichi, a man"),
    ("7", "Ren, a man"),
    ("8", "Jun, a man"),
    ("9", "Takeo, a man"),
];
pub const SPEEDS: &[(&str, &str)] = &[
    ("0.8", "0.8×"),
    ("0.9", "0.9×"),
    ("1", "1×"),
    ("1.1", "1.1×"),
    ("1.25", "1.25×"),
    ("1.5", "1.5×"),
    ("1.75", "1.75×"),
];
const LONGEST: usize = 260;
const QUIET: f32 = 0.012;

pub fn folder(core: &Core) -> PathBuf {
    core.data.join("voice")
}

pub fn size() -> u64 {
    FILES.iter().map(|(_, size, _)| size).sum()
}

pub fn is_here(core: &Core) -> bool {
    let folder = folder(core);
    FILES.iter().all(|(name, size, _)| fs::metadata(folder.join(name)).is_ok_and(|file| file.len() == *size))
}

pub fn remove(core: &Core) -> Result<()> {
    Ok(fs::remove_dir_all(folder(core))?)
}

pub fn fetch(core: &Core, told: impl Fn(f32)) -> Result<()> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _held = ONE_AT_A_TIME.lock().unwrap();
    let folder = folder(core);
    fs::create_dir_all(&folder)?;
    let mut done = 0;
    for (name, size, hash) in FILES {
        let file = folder.join(name);
        if fs::metadata(&file).is_ok_and(|file| file.len() == size) {
            done += size;
            continue;
        }
        let part = folder.join(format!("{name}.part"));
        let request = core.http.get(format!("{FROM}/{name}")).config();
        let mut answer = request
            .timeout_global(Some(Duration::from_secs(3600)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .build()
            .call()
            .context("The voice could not be downloaded. Check your connection.")?;
        let mut from = answer.body_mut().as_reader().take(size + 1);
        let (mut to, mut sum) = (fs::File::create(&part)?, Sha256::new());
        let mut piece = vec![0; 256 << 10];
        loop {
            let read = from.read(&mut piece).context("The download stopped. Try again.")?;
            if read == 0 {
                break;
            }
            to.write_all(&piece[..read])?;
            sum.update(&piece[..read]);
            done += read as u64;
            told(done as f32 / self::size() as f32);
        }
        to.sync_all()?;
        let sum: String = sum.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
        ensure!(sum == hash, "The voice arrived damaged. Try again.");
        fs::rename(part, file)?;
    }
    Ok(())
}

pub struct Voice {
    speaks: OfflineTts,
    lang: String,
}

pub struct Manner {
    pub who: i32,
    pub speed: f32,
}

impl Manner {
    pub fn read(core: &Core) -> Self {
        let kept = |key: &str| core.store.setting(key);
        let who = kept(WHO).and_then(|text| text.parse().ok()).unwrap_or(0);
        Self { who, speed: kept(SPEED).and_then(|text| text.parse().ok()).unwrap_or(1.) }
    }
}

impl Voice {
    pub fn open(core: &Core, lang: &str) -> Result<Self> {
        let folder = folder(core);
        let file = |name: &str| Some(folder.join(name).to_string_lossy().into_owned());
        let cores = std::thread::available_parallelism().map_or(2, |count| count.get());
        let config = OfflineTtsConfig {
            model: OfflineTtsModelConfig {
                supertonic: OfflineTtsSupertonicModelConfig {
                    duration_predictor: file("duration_predictor.int8.onnx"),
                    text_encoder: file("text_encoder.int8.onnx"),
                    vector_estimator: file("vector_estimator.int8.onnx"),
                    vocoder: file("vocoder.int8.onnx"),
                    tts_json: file("tts.json"),
                    unicode_indexer: file("unicode_indexer.bin"),
                    voice_style: file("voice.bin"),
                },
                num_threads: (cores / 2).clamp(1, 4) as i32,
                ..Default::default()
            },
            ..Default::default()
        };
        let speaks = OfflineTts::create(&config).context("The voice did not start.")?;
        let short = lang.split(['-', '_']).next().unwrap_or_default().to_lowercase();
        let lang = if LANGUAGES.contains(&short.as_str()) { short } else { "na".into() };
        Ok(Self { speaks, lang })
    }

    pub fn say(&self, text: &str, manner: &Manner, rate: u32) -> Result<Vec<f32>> {
        let config = GenerationConfig {
            sid: manner.who.clamp(0, self.speaks.num_speakers() - 1),
            speed: manner.speed,
            num_steps: if cfg!(target_os = "android") { 5 } else { 8 },
            extra: Some([("lang".to_owned(), self.lang.clone().into())].into()),
            ..Default::default()
        };
        let text = text.replace('\0', "");
        let sound = self
            .speaks
            .generate_with_config(&text, &config, None::<fn(&[f32], f32) -> bool>)
            .context("The voice could not read this.")?;
        let own = sound.sample_rate();
        let spoken = trimmed(sound.samples(), own as usize);
        if own as u32 == rate {
            return Ok(spoken.to_vec());
        }
        let resampler = LinearResampler::create(own, rate as i32).context("The speaker's rate cannot be used.")?;
        Ok(resampler.resample(spoken, true))
    }
}

fn trimmed(sound: &[f32], rate: usize) -> &[f32] {
    let loud = |sample: &f32| sample.abs() > QUIET;
    let Some(first) = sound.iter().position(loud) else { return &[] };
    let last = sound.iter().rposition(loud).unwrap_or(first);
    &sound[first.saturating_sub(rate / 25)..(last + rate / 8).min(sound.len())]
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub block: usize,
    pub range: Range<usize>,
    pub text: String,
    pub pause: f32,
}

pub fn parts(blocks: &[Block]) -> Vec<Part> {
    let mut all = Vec::new();
    for (block, found) in blocks.iter().enumerate() {
        let text: String = found.runs.iter().map(|run| run.text.as_str()).collect();
        let after = match found.kind {
            BlockKind::Image => continue,
            BlockKind::Break => {
                if let Some(Part { pause, .. }) = all.last_mut() {
                    *pause = 1.1;
                }
                continue;
            }
            BlockKind::Heading => 0.8,
            BlockKind::Text | BlockKind::Quote => 0.45,
        };
        let first = all.len();
        for range in sentences(&text) {
            let said = text[range.clone()].trim().to_owned();
            if said.chars().any(char::is_alphanumeric) {
                all.push(Part { block, range, text: said, pause: 0.12 });
            }
        }
        if all.len() > first
            && let Some(last) = all.last_mut()
        {
            last.pause = after;
        }
    }
    all
}

fn sentences(text: &str) -> Vec<Range<usize>> {
    const SHORT: [&str; 12] =
        ["Mr.", "Mrs.", "Ms.", "Dr.", "St.", "Prof.", "Jr.", "Sr.", "Lt.", "Capt.", "Vol.", "No."];
    let mut found: Vec<Range<usize>> = Vec::new();
    for (start, piece) in text.split_sentence_bound_indices() {
        let end = start + piece.len();
        let goes_on = |before: &Range<usize>| {
            let before = text[before.clone()].trim_end();
            SHORT.iter().any(|short| before.ends_with(short))
                || before.chars().filter(|c| c.is_alphanumeric()).count() < 3
        };
        match found.last_mut() {
            Some(before) if goes_on(before) => before.end = end,
            _ => found.push(start..end),
        }
    }
    found.into_iter().flat_map(|range| shorter(text, range)).collect()
}

fn shorter(text: &str, mut range: Range<usize>) -> Vec<Range<usize>> {
    let mut pieces = Vec::new();
    while text[range.clone()].chars().count() > LONGEST {
        let piece = &text[range.clone()];
        let limit = piece.char_indices().nth(LONGEST).map_or(piece.len(), |(at, _)| at);
        let after = |marks: &[char]| {
            piece[..limit]
                .char_indices()
                .filter(|(_, c)| marks.contains(c))
                .map(|(at, c)| at + c.len_utf8())
                .next_back()
        };
        let cut = after(&[',', ';', ':', '—', '、', '，', '；']).filter(|at| *at > limit / 4);
        let cut = cut.or_else(|| after(&[' '])).unwrap_or(limit);
        pieces.push(range.start..range.start + cut);
        range.start += cut;
    }
    if !range.is_empty() {
        pieces.push(range);
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Run;

    fn block(kind: BlockKind, runs: &[&str]) -> Block {
        let runs = runs.iter().map(|text| Run { text: (*text).into(), bold: false, italic: false }).collect();
        Block { kind, runs, url: None }
    }

    #[test]
    fn a_chapter_is_read_whole_and_in_order() {
        let long = "word ".repeat(200) + "「行こう」と彼は言った。";
        let blocks = [
            block(BlockKind::Heading, &["Chapter 1"]),
            block(BlockKind::Text, &["Mr. Smith ", "came", " in. \"Hello!\" he said. Nobody answered."]),
            block(BlockKind::Image, &[]),
            block(BlockKind::Text, &["* * *"]),
            block(BlockKind::Break, &[]),
            block(BlockKind::Text, &[&long]),
        ];
        let parts = parts(&blocks);
        assert_eq!(parts[0].text, "Chapter 1");
        assert_eq!(parts[1].text, "Mr. Smith came in.");
        assert!(parts.iter().all(|part| part.block != 2 && part.block != 3 && part.text.chars().count() <= LONGEST));
        let of = |ix: usize| parts.iter().filter(move |part| part.block == ix);
        assert_eq!(of(1).next_back().unwrap().pause, 1.1);
        assert_eq!(of(5).map(|part| part.range.len()).sum::<usize>(), long.len());
        for part in &parts {
            let text: String = blocks[part.block].runs.iter().map(|run| run.text.as_str()).collect();
            assert_eq!(text[part.range.clone()].trim(), part.text);
        }
    }

    #[test]
    fn the_voice_speaks() {
        if std::env::var_os("KOMADO_TEST_VOICE").is_none() {
            return;
        }
        let folders = directories::ProjectDirs::from("", "", "komado").unwrap();
        let core = Core::open(folders.data_dir().into(), folders.cache_dir().into()).unwrap();
        fetch(&core, |_| {}).unwrap();
        assert!(is_here(&core));
        let voice = Voice::open(&core, "en-US").unwrap();
        let started = std::time::Instant::now();
        let text = "The door opened by itself, and for a moment nobody in the room said a word.";
        let sound = voice.say(text, &Manner { who: 5, speed: 1. }, 48_000).unwrap();
        let (long, took) = (sound.len() as f32 / 48_000., started.elapsed().as_secs_f32());
        println!("{long} seconds of speech in {took}");
        assert!((2.5..9.).contains(&long) && took < long);
        assert!(sound.iter().any(|sample| sample.abs() > 0.05));
        assert_eq!(Voice::open(&core, "zh").unwrap().lang, "na");
    }
}
