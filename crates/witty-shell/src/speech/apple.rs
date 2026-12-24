//! Apple's Speech framework, hearing through an audio engine of its own. Everything it uses lives on one thread for as
//! long as it listens. Apple TV has no such framework: dictation there is the system keyboard's.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use block2::RcBlock;
use objc2::AnyThread;
use objc2_avf_audio::{AVAudioEngine, AVAudioPCMBuffer, AVAudioTime};
use objc2_foundation::{NSBundle, NSError, ns_string};
use objc2_speech::{
    SFSpeechAudioBufferRecognitionRequest, SFSpeechRecognitionResult, SFSpeechRecognizer,
    SFSpeechRecognizerAuthorizationStatus,
};

use super::{Report, Speech, Spoken};

/// How long after the last word it takes the sentence as over.
const QUIET: Duration = Duration::from_millis(2500);
/// How long it waits for a first word.
const PATIENCE: Duration = Duration::from_secs(10);

enum Message {
    Heard(String, bool),
    Broke(String),
    Stop,
}

static LISTENING: Mutex<Option<Sender<Message>>> = Mutex::new(None);

pub struct Recognizer;

impl Recognizer {
    pub fn here() -> Option<&'static dyn Speech> {
        static HERE: OnceLock<bool> = OnceLock::new();
        // A program that isn't in a bundle which says why it listens would be stopped by the system for asking.
        let here = *HERE.get_or_init(|| {
            let says = |key| NSBundle::mainBundle().objectForInfoDictionaryKey(key).is_some();
            says(ns_string!("NSSpeechRecognitionUsageDescription")) && says(ns_string!("NSMicrophoneUsageDescription"))
        });
        here.then_some(&Self as &dyn Speech)
    }
}

impl Speech for Recognizer {
    fn start(&self, report: Report) -> Result<(), String> {
        let (sender, receiver) = channel();
        if let Some(earlier) = LISTENING.lock().unwrap_or_else(PoisonError::into_inner).replace(sender.clone()) {
            let _ = earlier.send(Message::Stop);
        }
        std::thread::Builder::new()
            .name("speech".into())
            .spawn(move || match listen(&report, sender, &receiver) {
                Ok(()) => report(Spoken::Stopped),
                Err(why) => report(Spoken::Failed(why)),
            })
            .map(drop)
            .map_err(|error| error.to_string())
    }

    fn stop(&self) {
        if let Some(listening) = LISTENING.lock().unwrap_or_else(PoisonError::into_inner).take() {
            let _ = listening.send(Message::Stop);
        }
    }
}

/// Asks, the first time, whether what is said may be turned into words.
fn allowed() -> bool {
    // SAFETY: asking how things stand takes nothing.
    let mut status = unsafe { SFSpeechRecognizer::authorizationStatus() };
    if status == SFSpeechRecognizerAuthorizationStatus::NotDetermined {
        let (sender, receiver) = channel();
        let answered = RcBlock::new(move |status: SFSpeechRecognizerAuthorizationStatus| {
            let _ = sender.send(status);
        });
        // SAFETY: the block is kept by the system until it has called it.
        unsafe { SFSpeechRecognizer::requestAuthorization(&answered) };
        status = receiver.recv().unwrap_or(SFSpeechRecognizerAuthorizationStatus::Denied);
    }
    status == SFSpeechRecognizerAuthorizationStatus::Authorized
}

/// The audio session records while it listens, and only plays again after.
#[cfg(target_os = "ios")]
fn session(records: bool) -> Result<(), String> {
    use objc2_avf_audio::{AVAudioSession, AVAudioSessionCategoryPlayAndRecord, AVAudioSessionCategoryPlayback};
    // SAFETY: the categories are constants of the framework's.
    unsafe {
        let category = if records { AVAudioSessionCategoryPlayAndRecord } else { AVAudioSessionCategoryPlayback };
        let Some(category) = category else { return Ok(()) };
        AVAudioSession::sharedInstance().setCategory_error(category).map_err(|error| error.to_string())
    }
}

#[cfg(not(target_os = "ios"))]
fn session(_: bool) -> Result<(), String> {
    Ok(())
}

fn listen(report: &Report, sender: Sender<Message>, receiver: &Receiver<Message>) -> Result<(), String> {
    if !allowed() {
        return Err("Speech recognition wasn't allowed. It can be allowed in the system's privacy settings.".into());
    }
    const NO_SERVICE: &str = "Speech recognition isn't available now.";
    // SAFETY: a fresh recognizer for the person's own language, which may be none.
    let recognizer = unsafe { SFSpeechRecognizer::init(SFSpeechRecognizer::alloc()) }.ok_or(NO_SERVICE)?;
    // SAFETY: only reads the recognizer.
    if !unsafe { recognizer.isAvailable() } {
        return Err(NO_SERVICE.into());
    }
    session(true)?;
    // SAFETY: objects made and used on this thread alone, but for the blocks, which the framework calls while they are
    // kept here. The tap is taken off before the request goes.
    let done = unsafe {
        let request = SFSpeechAudioBufferRecognitionRequest::new();
        request.setShouldReportPartialResults(true);
        let engine = AVAudioEngine::new();
        let microphone = engine.inputNode();
        let format = microphone.outputFormatForBus(0);
        if format.sampleRate() <= 0.0 {
            session(false)?;
            return Err("There is no microphone to hear with.".into());
        }
        let into = request.clone();
        let tap =
            RcBlock::new(move |buffer: std::ptr::NonNull<AVAudioPCMBuffer>, _: std::ptr::NonNull<AVAudioTime>| {
                into.appendAudioPCMBuffer(buffer.as_ref());
            });
        microphone.installTapOnBus_bufferSize_format_block(0, 1024, Some(&format), RcBlock::as_ptr(&tap));
        let heard = RcBlock::new(move |result: *mut SFSpeechRecognitionResult, error: *mut NSError| {
            if let Some(result) = result.as_ref() {
                let words = result.bestTranscription().formattedString().to_string();
                let _ = sender.send(Message::Heard(words, result.isFinal()));
            } else if let Some(error) = error.as_ref() {
                let _ = sender.send(Message::Broke(error.localizedDescription().to_string()));
            }
        });
        let task = recognizer.recognitionTaskWithRequest_resultHandler(&request, &heard);
        engine.prepare();
        let done = match engine.startAndReturnError() {
            Err(error) => Err(format!("The microphone couldn't be used. {}", error.localizedDescription())),
            Ok(()) => {
                let mut wait = PATIENCE;
                let mut ending = false;
                let mut last = String::new();
                loop {
                    match receiver.recv_timeout(wait) {
                        Ok(Message::Heard(words, done)) => {
                            last.clone_from(&words);
                            report(Spoken::Words { words, done });
                            if done {
                                break Ok(());
                            }
                            wait = QUIET;
                        }
                        Ok(Message::Broke(why)) => {
                            break if last.is_empty() && !ending { Err(why) } else { Ok(()) };
                        }
                        // Stopped, or nobody said any more: no more sound, and the last words still come.
                        Ok(Message::Stop) | Err(_) if !ending => {
                            ending = true;
                            engine.stop();
                            request.endAudio();
                            wait = QUIET;
                        }
                        _ => {
                            if !last.is_empty() {
                                report(Spoken::Words { words: last, done: true });
                            }
                            break Ok(());
                        }
                    }
                }
            }
        };
        engine.stop();
        microphone.removeTapOnBus(0);
        task.cancel();
        done
    };
    session(false)?;
    done
}
