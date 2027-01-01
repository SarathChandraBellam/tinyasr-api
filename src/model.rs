use std::{io::Read, sync::OnceLock};

use flate2::read::GzDecoder;
use tinyasr::{Files, Models, Word};

const ASR: &[u8] = include_bytes!(env!("TINYASR_ASR_ASSET"));
const VAD: &[u8] = include_bytes!(env!("TINYASR_VAD_ASSET"));
pub const LANGUAGES: [&str; 3] = ["en", "ru", "uk"];
static MODELS: OnceLock<Result<Models, String>> = OnceLock::new();

pub fn models() -> Result<&'static Models, String> {
    MODELS.get_or_init(load).as_ref().map_err(Clone::clone)
}

fn load() -> Result<Models, String> {
    fn inflate(data: &[u8]) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        GzDecoder::new(data)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        Ok(bytes)
    }
    let models = Models::load(Files {
        asr: &inflate(ASR)?,
        vad: &inflate(VAD)?,
    })
    .map_err(str::to_owned)?;
    let languages = models.langs();
    if !LANGUAGES
        .iter()
        .all(|language| languages.contains(language))
    {
        return Err("Unexpected TinyASR language pack".into());
    }
    Ok(models)
}

pub fn append_words(text: &mut String, words: impl IntoIterator<Item = Word>) {
    for word in words {
        if !text.is_empty() && !word.join {
            text.push(' ');
        }
        text.push_str(&word.text);
    }
}
