use std::{
    collections::VecDeque,
    future::Future,
    time::{Duration, Instant},
};

use sha2::{Digest, Sha256};
use tokio::sync::{Mutex, watch};

use super::{ApiError, Transcript};

// Warm-instance cache keyed by audio bytes, language, and content type.
const TTL: Duration = Duration::from_secs(300);
const MAX_ENTRIES: usize = 128;
const MAX_TEXT_BYTES: usize = 16 * 1024;
type Key = [u8; 32];
type Outcome = Result<Transcript, ApiError>;

pub enum Status {
    Hit,
    Miss,
    Coalesced,
    Bypass,
}

impl Status {
    pub fn header(self) -> &'static str {
        match self {
            Self::Hit => "HIT",
            Self::Miss => "MISS",
            Self::Coalesced => "COALESCED",
            Self::Bypass => "BYPASS",
        }
    }
}

struct Entry {
    key: Key,
    transcript: Transcript,
    expires_at: Instant,
}

struct Flight {
    key: Option<Key>,
    result: watch::Receiver<Option<Outcome>>,
}

struct State {
    entries: VecDeque<Entry>,
    flight: Option<Flight>,
}

static STATE: Mutex<State> = Mutex::const_new(State {
    entries: VecDeque::new(),
    flight: None,
});

pub fn key(body: &[u8], language: &str, content_type: &str) -> Key {
    let mut hash = Sha256::new();
    for part in [language.as_bytes(), content_type.as_bytes(), body] {
        hash.update((part.len() as u64).to_be_bytes());
        hash.update(part);
    }
    hash.finalize().into()
}

pub async fn transcribe(
    key: Option<Key>,
    work: impl Future<Output = Outcome> + Send + 'static,
) -> Result<(Transcript, Status), ApiError> {
    let (mut result, status) = {
        let mut state = STATE.lock().await;
        let now = Instant::now();
        state.entries.retain(|entry| entry.expires_at > now);
        if let Some(key) = key
            && let Some(index) = state.entries.iter().position(|entry| entry.key == key)
        {
            let entry = state.entries.remove(index).expect("cache index");
            let transcript = entry.transcript.clone();
            state.entries.push_back(entry);
            return Ok((transcript, Status::Hit));
        }

        match &state.flight {
            Some(flight) if key.is_some() && flight.key == key => {
                (flight.result.clone(), Status::Coalesced)
            }
            Some(_) => return Err(ApiError::busy()),
            None => {
                let (sender, receiver) = watch::channel(None);
                state.flight = Some(Flight {
                    key,
                    result: receiver.clone(),
                });
                // Own the work independently of any client disconnect.
                tokio::spawn(async move {
                    let outcome = work.await;
                    let mut state = STATE.lock().await;
                    if let (Some(key), Ok(transcript)) = (key, &outcome)
                        && transcript.text.len() <= MAX_TEXT_BYTES
                    {
                        if state.entries.len() == MAX_ENTRIES {
                            state.entries.pop_front();
                        }
                        state.entries.push_back(Entry {
                            key,
                            transcript: transcript.clone(),
                            expires_at: Instant::now() + TTL,
                        });
                    }
                    state.flight = None;
                    sender.send_replace(Some(outcome));
                });
                let status = if key.is_some() {
                    Status::Miss
                } else {
                    Status::Bypass
                };
                (receiver, status)
            }
        }
    };
    let outcome = result
        .wait_for(Option::is_some)
        .await
        .map_err(|_| ApiError::internal())?;
    outcome
        .as_ref()
        .expect("completed transcription")
        .clone()
        .map(|transcript| (transcript, status))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_is_scoped_to_audio_language_and_content_type() {
        let baseline = key(b"clip-a", "en", "audio/wav");
        assert_eq!(baseline, key(b"clip-a", "en", "audio/wav"));
        assert_ne!(baseline, key(b"clip-b", "en", "audio/wav"));
        assert_ne!(baseline, key(b"clip-a", "ru", "audio/wav"));
        assert_ne!(baseline, key(b"clip-a", "en", "audio/ogg"));
    }
}
