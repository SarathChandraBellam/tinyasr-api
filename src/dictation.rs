//! On-device dictation for 16 kHz mono floating-point PCM in [-1, 1].
use serde::Serialize;
use tinyasr::{Event, Session};

use crate::model;

pub use tinyasr::SAMPLE_RATE;

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Update {
    /// A full display snapshot, including the recent words that can still change.
    Partial { text: String },
    /// The complete transcript after ending the session.
    Final { text: String },
}

pub struct Dictation {
    session: Session<'static>,
    committed: String,
    displayed: String,
}

impl Dictation {
    pub fn new(language: &str) -> Result<Self, String> {
        if !model::LANGUAGES.contains(&language) {
            return Err("Use en, ru, or uk".into());
        }
        Ok(Self {
            session: Session::new(model::models()?, &[language], Default::default()),
            committed: String::new(),
            displayed: String::new(),
        })
    }

    pub fn push(&mut self, samples: &[f32]) -> Option<Update> {
        let events = self.session.push(samples);
        let display = self.apply(events)?;
        if self.displayed == display {
            return None;
        }
        self.displayed.clone_from(&display);
        Some(Update::Partial { text: display })
    }

    pub fn finish(mut self) -> Update {
        let events = self.session.finish();
        let _ = self.apply(events);
        Update::Final {
            text: self.committed,
        }
    }

    fn apply(&mut self, events: Vec<Event>) -> Option<String> {
        let mut pending = None;
        let mut changed = false;
        for event in events {
            match event {
                Event::Commit(words) => {
                    model::append_words(&mut self.committed, words);
                    pending = None;
                    changed = true;
                }
                Event::Replace(words) => {
                    self.committed.clear();
                    model::append_words(&mut self.committed, words);
                    pending = None;
                    changed = true;
                }
                Event::Partial { open, tail } => {
                    let mut snapshot = self.committed.clone();
                    model::append_words(&mut snapshot, open.into_iter().chain(tail));
                    pending = Some(snapshot);
                    changed = true;
                }
                Event::Language(_) | Event::Eou { .. } => {}
            }
        }
        changed.then(|| pending.unwrap_or_else(|| self.committed.clone()))
    }
}
