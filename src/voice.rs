use crate::core::Core;
use crate::model::{Block, BlockKind};
use anyhow::{Context as _, Result, ensure};
use loqui_g2p::{Dialect, G2p, OovFallback, UNKNOWN};
use sha2::{Digest, Sha256};
use sherpa_onnx::{
    GenerationConfig, LinearResampler, OfflineTts, OfflineTtsConfig, OfflineTtsKokoroModelConfig,
    OfflineTtsModelConfig, OfflineTtsSupertonicModelConfig,
};
use std::{
    cell::OnceCell,
    fs,
    io::{Read, Write},
    ops::Range,
    path::PathBuf,
    sync::Mutex,
    time::Duration,
};
use unicode_segmentation::UnicodeSegmentation;

type File = (&'static str, u64, &'static str);
type Choice = (&'static str, &'static str);

const SUPERTONIC: &str = "https://huggingface.co/csukuangfj2/sherpa-onnx-supertonic-3-tts-int8-2026-05-11/resolve/cca5a0e6c96e1d2c720986bf7e75fcc81dee3ae4";
const SUPERTONIC_FILES: &[File] = &[
    ("duration_predictor.int8.onnx", 3_700_147, "c3eb91414d5ff8a7a239b7fe9e34e7e2bf8a8140d8375ffb14718b1c639325db"),
    ("text_encoder.int8.onnx", 36_416_150, "c7befd5ea8c3119769e8a6c1486c4edc6a3bc8365c67621c881bbb774b9902ff"),
    ("vector_estimator.int8.onnx", 78_400_833, "20cd86fa5c6effedfda0e7cffe5b0569ca401c440a0c3a1d72bf39286c0db3fd"),
    ("vocoder.int8.onnx", 25_991_073, "e923d60f53f95eb1ce235f1dc33ec56d9c057823c96fa6f8acf98f32b0da6152"),
    ("tts.json", 8_253, "42078d3aef1cd43ab43021f3c54f47d2d75ceb4e75f627f118890128b06a0d09"),
    ("unicode_indexer.bin", 262_144, "8402ca48e5189a8950138580b0fff64db6f072f24ac07cd54ba8b2fbb9883b30"),
    ("voice.bin", 517_168, "67d5209b0ee8ce6c74105ffbe12fe6a7628aea3b4ba2fcb308a4a67938a93ce8"),
];
const KOKORO: &str =
    "https://huggingface.co/csukuangfj/kokoro-multi-lang-v1_0/resolve/f7b96bb6bef5c5da4d3aa4f4e0498fbbf62dc78b";
const KOKORO_FILES: &[File] = &[
    ("model.onnx", 325_560_556, "b40f62b166ac8164b0627ef48a0b358eda0985e272fb03ef5252e7206305da11"),
    ("voices.bin", 28_200_960, "1c5a5b983d3d50d8586d437a51f3faa2da7919ce76a013c081e65671a3447c29"),
    ("tokens.txt", 687, "6ebb6bb288f20f3ae8d004d3c2ca27697da27c037d75e81a60e2a6a663f95425"),
    ("lexicon-us-en.txt", 5_956_885, "7daaab53a181be9885b853a8582bf1838186317e5dadacbcef9c426d6fa0da14"),
];
const LANGUAGES: &[&str] = &[
    "en", "ko", "ja", "ar", "bg", "cs", "da", "de", "el", "es", "et", "fi", "fr", "hi", "hr", "hu", "id", "it", "lt",
    "lv", "nl", "pl", "pt", "ro", "ru", "sk", "sl", "sv", "tr", "uk", "vi",
];
const FIRST_BRITISH: i32 = 20;
pub const MODEL: &str = "voice.model";
pub const SPEED: &str = "voice.speed";
pub const PAUSES: &str = "voice.pauses";
const SUPERTONIC_PEOPLE: &[Choice] = &[
    ("", "The same voice"),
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
const KOKORO_PEOPLE: &[Choice] = &[
    ("", "The same voice"),
    ("3", "Heart, a woman"),
    ("2", "Bella, a woman"),
    ("9", "Sarah, a woman"),
    ("5", "Kore, a woman"),
    ("6", "Nicole, who whispers"),
    ("21", "Emma, a British woman"),
    ("22", "Isabella, a British woman"),
    ("14", "Fenrir, a man"),
    ("16", "Michael, a man"),
    ("18", "Puck, a man"),
    ("13", "Eric, a man"),
    ("26", "George, a British man"),
    ("25", "Fable, a British man"),
];
pub const SPEEDS: &[Choice] = &[
    ("0.8", "0.8×"),
    ("0.9", "0.9×"),
    ("1", "1×"),
    ("1.1", "1.1×"),
    ("1.25", "1.25×"),
    ("1.5", "1.5×"),
    ("1.75", "1.75×"),
];
pub const REST: &[Choice] = &[("0.5", "Short"), ("1", "Normal"), ("1.8", "Long")];
const QUOTES: &[(char, char)] = &[('“', '”'), ('"', '"'), ('„', '“'), ('«', '»'), ('「', '」'), ('『', '』')];
const LONGEST: usize = 260;
const QUIET: f32 = 0.012;
const LOUDEST: f32 = 0.95;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Model {
    Kokoro,
    Supertonic,
}

impl Model {
    pub const ALL: [Self; 2] = [Self::Kokoro, Self::Supertonic];

    pub fn chosen(core: &Core) -> Self {
        let kept = core.store.setting(MODEL);
        let usual = if cfg!(target_os = "android") { Self::Supertonic } else { Self::Kokoro };
        Self::ALL.into_iter().find(|model| kept.as_deref() == Some(model.key())).unwrap_or(usual)
    }

    pub fn for_language(lang: &str) -> Vec<Self> {
        if short(lang) == "en" { Self::ALL.to_vec() } else { vec![Self::Supertonic] }
    }

    pub fn reader(core: &Core, lang: &str) -> Self {
        let chosen = Self::chosen(core);
        if Self::for_language(lang).contains(&chosen) { chosen } else { Self::Supertonic }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Kokoro => "kokoro",
            Self::Supertonic => "supertonic",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Kokoro => "Kokoro",
            Self::Supertonic => "Supertonic",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Self::Kokoro => "The larger one, with more feeling. Reads English, and needs a fast phone or a computer.",
            Self::Supertonic => "Small and quick. Reads 31 languages, and whatever Kokoro cannot.",
        }
    }

    pub fn who(self) -> &'static str {
        match self {
            Self::Kokoro => "voice.who.kokoro",
            Self::Supertonic => "voice.who",
        }
    }

    pub fn said(self) -> &'static str {
        match self {
            Self::Kokoro => "voice.said.kokoro",
            Self::Supertonic => "voice.said",
        }
    }

    pub fn others(self) -> &'static [Choice] {
        match self {
            Self::Kokoro => KOKORO_PEOPLE,
            Self::Supertonic => SUPERTONIC_PEOPLE,
        }
    }

    pub fn people(self) -> &'static [Choice] {
        &self.others()[1..]
    }

    fn files(self) -> (&'static str, &'static [File]) {
        match self {
            Self::Kokoro => (KOKORO, KOKORO_FILES),
            Self::Supertonic => (SUPERTONIC, SUPERTONIC_FILES),
        }
    }

    fn folder(self, core: &Core) -> PathBuf {
        core.data.join(match self {
            Self::Kokoro => "voice-kokoro",
            Self::Supertonic => "voice",
        })
    }

    pub fn size(self) -> u64 {
        self.files().1.iter().map(|(_, size, _)| size).sum()
    }

    pub fn is_here(self, core: &Core) -> bool {
        let folder = self.folder(core);
        let whole = |(name, size, _): &File| fs::metadata(folder.join(name)).is_ok_and(|file| file.len() == *size);
        self.files().1.iter().all(whole)
    }

    pub fn remove(self, core: &Core) -> Result<()> {
        Ok(fs::remove_dir_all(self.folder(core))?)
    }

    pub fn fetch(self, core: &Core, told: impl Fn(f32)) -> Result<()> {
        static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
        let _held = ONE_AT_A_TIME.lock().unwrap();
        let folder = self.folder(core);
        fs::create_dir_all(&folder)?;
        let (from, files) = self.files();
        let mut done = 0;
        for &(name, size, hash) in files {
            let file = folder.join(name);
            if fs::metadata(&file).is_ok_and(|file| file.len() == size) {
                done += size;
                continue;
            }
            let part = folder.join(format!("{name}.part"));
            let request = core.http.get(format!("{from}/{name}")).config();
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
                told(done as f32 / self.size() as f32);
            }
            to.sync_all()?;
            let sum: String = sum.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
            ensure!(sum == hash, "The voice arrived damaged. Try again.");
            fs::rename(part, file)?;
        }
        Ok(())
    }

    fn config(self, core: &Core) -> OfflineTtsModelConfig {
        let folder = self.folder(core);
        let file = |name: &str| Some(folder.join(name).to_string_lossy().into_owned());
        let cores = std::thread::available_parallelism().map_or(2, |count| count.get());
        let num_threads = (cores / 2).clamp(1, 4) as i32;
        match self {
            Self::Kokoro => OfflineTtsModelConfig {
                kokoro: OfflineTtsKokoroModelConfig {
                    model: file("model.onnx"),
                    voices: file("voices.bin"),
                    tokens: file("tokens.txt"),
                    lexicon: file("lexicon-us-en.txt"),
                    ..Default::default()
                },
                num_threads,
                ..Default::default()
            },
            Self::Supertonic => OfflineTtsModelConfig {
                supertonic: OfflineTtsSupertonicModelConfig {
                    duration_predictor: file("duration_predictor.int8.onnx"),
                    text_encoder: file("text_encoder.int8.onnx"),
                    vector_estimator: file("vector_estimator.int8.onnx"),
                    vocoder: file("vocoder.int8.onnx"),
                    tts_json: file("tts.json"),
                    unicode_indexer: file("unicode_indexer.bin"),
                    voice_style: file("voice.bin"),
                },
                num_threads,
                ..Default::default()
            },
        }
    }
}

fn short(lang: &str) -> String {
    lang.split(['-', '_']).next().unwrap_or_default().to_lowercase()
}

fn spoken_as(lang: &str) -> String {
    let short = short(lang);
    if LANGUAGES.contains(&short.as_str()) { short } else { "na".into() }
}

pub struct Voice {
    speaks: OfflineTts,
    pub model: Model,
    lang: String,
    american: OnceCell<G2p>,
    british: OnceCell<G2p>,
}

pub struct Manner {
    who: i32,
    said: Option<i32>,
    speed: f32,
    pauses: f32,
}

impl Manner {
    pub fn read(core: &Core, model: Model) -> Self {
        let number = |key: &str| core.store.setting(key).and_then(|text| text.parse::<f32>().ok());
        let who = |key: &str| -> Option<i32> {
            let kept = core.store.setting(key)?;
            model.people().iter().find(|(who, _)| *who == kept)?.0.parse().ok()
        };
        let first: i32 = model.people()[0].0.parse().unwrap_or(0);
        Self {
            who: who(model.who()).unwrap_or(first),
            said: who(model.said()),
            speed: number(SPEED).unwrap_or(1.),
            pauses: number(PAUSES).unwrap_or(1.),
        }
    }

    pub fn has_two(&self) -> bool {
        self.said.is_some()
    }
}

impl Voice {
    pub fn open(core: &Core, lang: &str) -> Result<Self> {
        let model = Model::reader(core, lang);
        let config = OfflineTtsConfig { model: model.config(core), ..Default::default() };
        let speaks = OfflineTts::create(&config).context("The voice did not start.")?;
        Ok(Self { speaks, model, lang: lang.to_owned(), american: OnceCell::new(), british: OnceCell::new() })
    }

    pub fn is_wanted(&self, core: &Core) -> bool {
        let wanted = Model::reader(core, &self.lang);
        wanted == self.model || !wanted.is_here(core)
    }

    fn sounds(&self, text: &str, who: i32) -> Result<Vec<i32>> {
        let (kept, dialect) = match who {
            FIRST_BRITISH.. => (&self.british, Dialect::British),
            _ => (&self.american, Dialect::American),
        };
        let speech = match kept.get() {
            Some(speech) => speech,
            None => {
                let speech = G2p::new(dialect, OovFallback::Neural).context("The voice did not start.")?;
                kept.get_or_init(|| speech)
            }
        };
        Ok(speech.phonemize(text).replace(UNKNOWN, "").chars().map(|sound| sound as i32).collect())
    }

    pub fn say(&self, part: &Part, manner: &Manner, rate: u32) -> Result<Vec<f32>> {
        let who = manner.said.filter(|_| part.said).unwrap_or(manner.who);
        let text = part.text.replace('\0', "");
        let mut config = GenerationConfig { sid: who, speed: manner.speed, silence_scale: 1., ..Default::default() };
        match self.model {
            Model::Kokoro => config.phoneme_codepoints = Some(vec![self.sounds(&text, who)?]),
            Model::Supertonic => {
                config.num_steps = if cfg!(target_os = "android") { 5 } else { 8 };
                config.extra = Some([("lang".to_owned(), spoken_as(&self.lang).into())].into());
            }
        }
        let sound = self
            .speaks
            .generate_with_config(&text, &config, None::<fn(&[f32], f32) -> bool>)
            .context("The voice could not read this.")?;
        let own = sound.sample_rate();
        let mut spoken = trimmed(sound.samples(), own as usize).to_vec();
        soften(&mut spoken, own as usize / 200);
        if own as u32 != rate {
            let resampler = LinearResampler::create(own, rate as i32).context("The speaker's rate cannot be used.")?;
            spoken = resampler.resample(&spoken, true);
        }
        spoken.resize(spoken.len() + (part.pause * manner.pauses * rate as f32) as usize, 0.);
        Ok(spoken)
    }
}

fn soften(sound: &mut [f32], edge: usize) {
    let peak = sound.iter().fold(0_f32, |peak, sample| peak.max(sample.abs()));
    let level = LOUDEST / peak.max(LOUDEST);
    let long = sound.len();
    for (at, sample) in sound.iter_mut().enumerate() {
        *sample *= level * (at.min(long - 1 - at) as f32 / edge as f32).min(1.);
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
    pub said: bool,
}

pub fn parts(blocks: &[Block], two: bool) -> Vec<Part> {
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
        for (whole, said) in if two { voices(&text) } else { vec![(0..text.len(), false)] } {
            for range in sentences(&text[whole.clone()]) {
                let range = whole.start + range.start..whole.start + range.end;
                let words = text[range.clone()].trim().to_owned();
                if words.chars().any(char::is_alphanumeric) {
                    all.push(Part { block, range, text: words, pause: 0.12, said });
                }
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

fn voices(text: &str) -> Vec<(Range<usize>, bool)> {
    let mut found = Vec::new();
    let (mut told, mut from) = (0, 0);
    while let Some((open, close, at)) = text[from..]
        .char_indices()
        .find_map(|(at, c)| QUOTES.iter().find(|(open, _)| *open == c).map(|(open, close)| (*open, *close, from + at)))
    {
        let inside = at + open.len_utf8();
        let end = text[inside..].find(close).map(|long| inside + long);
        from = end.map_or(text.len(), |end| end + close.len_utf8());
        let last = text[inside..end.unwrap_or(text.len())].trim_end().chars().next_back();
        let is_speech = matches!(open, '「' | '『')
            || end.is_none()
            || last.is_some_and(|c| matches!(c, '.' | ',' | '!' | '?' | '…' | '—' | '-' | '–' | '~'));
        if is_speech {
            found.extend([(told..at, false), (at..from, true)]);
            told = from;
        }
    }
    found.push((told..text.len(), false));
    found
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
        let told_by_two = parts(&blocks, true);
        let said: Vec<&str> = told_by_two.iter().filter(|part| part.said).map(|part| part.text.as_str()).collect();
        assert_eq!(said, ["\"Hello!\"", "「行こう」"]);
        let parts = parts(&blocks, false);
        assert_eq!(parts[0].text, "Chapter 1");
        assert_eq!(parts[1].text, "Mr. Smith came in.");
        assert!(parts.iter().all(|part| part.block != 2 && part.block != 3 && part.text.chars().count() <= LONGEST));
        let of = |ix: usize| parts.iter().filter(move |part| part.block == ix);
        assert_eq!(of(1).next_back().unwrap().pause, 1.1);
        assert_eq!(of(5).map(|part| part.range.len()).sum::<usize>(), long.len());
        for part in parts.iter().chain(&told_by_two) {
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
        let text = "The door opened by itself, and for a moment nobody in the room said a word.";
        let part = &parts(&[block(BlockKind::Text, &[text])], false)[0];
        for model in Model::ALL {
            model.fetch(&core, |_| {}).unwrap();
            assert!(model.is_here(&core));
            core.store.set_setting(MODEL, model.key()).unwrap();
            let voice = Voice::open(&core, "en-US").unwrap();
            let started = std::time::Instant::now();
            let sound = voice.say(part, &Manner::read(&core, model), 48_000).unwrap();
            let (long, took) = (sound.len() as f32 / 48_000., started.elapsed().as_secs_f32());
            println!("{model:?}: {long} seconds of speech in {took}");
            assert!((2.5..9.).contains(&long) && sound.iter().any(|sample| sample.abs() > 0.05));
        }
    }

    #[test]
    fn a_language_without_a_voice_is_read_all_the_same() {
        assert_eq!((spoken_as("pt-BR").as_str(), spoken_as("zh").as_str()), ("pt", "na"));
    }
}
