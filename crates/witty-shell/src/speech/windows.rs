//! Windows' speech recognition. It listens for one sentence and answers when it is over.

use std::sync::{Mutex, PoisonError};

use windows_future::IAsyncOperation;
use windows::Media::SpeechRecognition::{SpeechRecognitionResult, SpeechRecognitionResultStatus, SpeechRecognizer};

use super::{Report, Speech, Spoken};

/// What is being listened for, to stop it.
static LISTENING: Mutex<Option<IAsyncOperation<SpeechRecognitionResult>>> = Mutex::new(None);

pub struct Recognizer;

impl Recognizer {
    pub fn here() -> Option<&'static dyn Speech> {
        Some(&Self)
    }
}

/// The one sentence, or why there is none.
fn sentence() -> windows::core::Result<Option<String>> {
    let recognizer = SpeechRecognizer::new()?;
    recognizer.CompileConstraintsAsync()?.join()?;
    let heard = recognizer.RecognizeAsync()?;
    *LISTENING.lock().unwrap_or_else(PoisonError::into_inner) = Some(heard.clone());
    let heard = heard.join()?;
    if heard.Status()? != SpeechRecognitionResultStatus::Success {
        return Ok(None);
    }
    Ok(Some(heard.Text()?.to_string()))
}

impl Speech for Recognizer {
    fn start(&self, report: Report) -> Result<(), String> {
        std::thread::Builder::new()
            .name("speech".into())
            .spawn(move || {
                match sentence() {
                    Ok(Some(words)) => report(Spoken::Words { words, done: true }),
                    Ok(None) => {}
                    Err(error) => {
                        log::warn!("Speech recognition failed: {error}");
                        return report(Spoken::Failed(
                            "Windows wouldn't listen. Turn on online speech recognition and the microphone in \
                             Settings, under Privacy."
                                .into(),
                        ));
                    }
                }
                report(Spoken::Stopped);
            })
            .map(drop)
            .map_err(|error| error.to_string())
    }

    fn stop(&self) {
        if let Some(heard) = LISTENING.lock().unwrap_or_else(PoisonError::into_inner).take() {
            // It ends the wait; what it had is not to be had.
            let _ = heard.Cancel();
        }
    }
}
