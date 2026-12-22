//! The sound of the music, decoded again beside the player.
//!
//! The visualizer decodes the same file itself, in a thread of its own, and keeps its place by the player's position: it
//! decodes only as far as a short way past where the player is, writes what it decoded into the core's [`SampleTap`],
//! and the core reads from the tap the moment that is being heard. Seeking and pausing are followed, not guessed: a jump
//! in the position moves the decoder; a pause stops it. The decoder is pure Rust (Symphonia), so it needs nothing
//! installed and works the same everywhere. (The one engine, `wmp-media`, has a tap of what it plays; reading that
//! instead is the next step, which would drop the second decode.)
//!
//! It only works for a file that can be read in pieces and that Symphonia knows (MP3, AAC, ALAC, FLAC, Vorbis, WAV,
//! in MP4, MKV, Ogg). Anything else (a stream the server makes on the fly, Opus) is said plainly, and the visualizer
//! moves to its pattern instead.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;
use witty_visualizer_core::tap::SampleTap;

pub use symphonia::core::io::MediaSource;

/// How far past the player's place the decoder stays, in seconds: the tap reads back from the newest sound by this much,
/// so the picture follows what's being heard and not what's about to be.
pub const LEAD: f64 = 0.25;
/// A gap between the decoder and where it should be, past which it seeks instead of decoding on to it, in seconds.
const JUMP: f64 = 1.5;
/// How far past where it should be the decoder may be before it counts as the player having gone back, in seconds.
const BEHIND: f64 = 0.5;
/// How long the decoder waits when it has nothing to do, or when nothing needs the sound.
const IDLE: Duration = Duration::from_millis(250);
const BUSY: Duration = Duration::from_millis(4);

/// What the follower is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Follow {
    /// Opening the file and finding its sound.
    Opening,
    /// Decoding along with the player.
    Following,
    /// It can't be followed, and why.
    Failed(String),
}

struct Shared {
    state: Mutex<Follow>,
    /// The player's place in seconds, when that was said, and whether it is going.
    place: Mutex<(f64, Instant, bool)>,
    stop: AtomicBool,
    /// How far the decoder has got, in seconds (for tests).
    decoded: Mutex<f64>,
}

/// Decodes the music alongside the player. Dropping it ends the thread.
pub struct Follower {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Follower {
    /// Starts a thread that calls `open` for the file, then follows. `open` may take a while (it is the network).
    pub fn start(
        open: impl FnOnce() -> Result<Box<dyn MediaSource>, String> + Send + 'static,
        tap: Arc<SampleTap>,
    ) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(Follow::Opening),
            place: Mutex::new((0.0, Instant::now(), false)),
            stop: AtomicBool::new(false),
            decoded: Mutex::new(0.0),
        });
        let inner = shared.clone();
        let thread = thread::Builder::new()
            .name("visualizer-sound".into())
            .spawn(move || {
                let outcome = open().and_then(|source| run(&inner, source, &tap));
                if let Err(why) = outcome {
                    log::info!("The visualizer can't follow the sound: {why}");
                    *lock(&inner.state) = Follow::Failed(why);
                }
            })
            .ok();
        Self { shared, thread }
    }

    /// Says where the player is, in seconds, and whether it is going. Call as often as the picture is drawn.
    pub fn set_place(&self, seconds: f64, playing: bool) {
        *lock(&self.shared.place) = (seconds.max(0.0), Instant::now(), playing);
        if let Some(thread) = &self.thread {
            thread.thread().unpark();
        }
    }

    pub fn state(&self) -> Follow {
        lock(&self.shared.state).clone()
    }

    /// How far the decoder has got, in seconds.
    pub fn decoded_to(&self) -> f64 {
        *lock(&self.shared.decoded)
    }
}

impl Drop for Follower {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = &self.thread {
            thread.thread().unpark();
        }
        // Not joined: the thread may be in the middle of a read from the network, and ends at its next turn.
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Where the player is now, taking the time since it was said into account while it goes.
fn place_now(shared: &Shared) -> (f64, bool) {
    let (seconds, at, going) = *lock(&shared.place);
    (if going { seconds + at.elapsed().as_secs_f64() } else { seconds }, going)
}

struct Decoding {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    rate: u32,
    time_base: Option<symphonia::core::units::TimeBase>,
}

fn open_decoder(source: Box<dyn MediaSource>) -> Result<Decoding, String> {
    let stream = MediaSourceStream::new(source, Default::default());
    let probed = symphonia::default::get_probe()
        .format(&Hint::new(), stream, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|error| format!("it isn't a sound file that can be followed ({error})"))?;
    let format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|track| track.codec_params.codec != symphonia::core::codecs::CODEC_TYPE_NULL)
        .ok_or("there is no sound in it")?;
    let rate = track.codec_params.sample_rate.ok_or("it doesn't say its sample rate")?;
    let decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|error| format!("its sound can't be decoded here ({error})"))?;
    Ok(Decoding { track: track.id, rate, time_base: track.codec_params.time_base, decoder, format })
}

fn run(shared: &Shared, source: Box<dyn MediaSource>, tap: &SampleTap) -> Result<(), String> {
    let mut d = open_decoder(source)?;
    tap.set_rate(d.rate);
    tap.set_delay_frames((LEAD * f64::from(d.rate)) as u32);
    *lock(&shared.state) = Follow::Following;
    // Where the decoder is, in seconds of the file.
    let mut at = 0.0f64;
    let mut buffer: Option<SampleBuffer<i16>> = None;
    let mut stereo: Vec<i16> = Vec::new();
    while !shared.stop.load(Ordering::Relaxed) {
        let (place, going) = place_now(shared);
        // Nobody wants the sound, or the player isn't going: nothing is decoded and nothing wakes it but the player.
        if !going || !tap.enabled() {
            thread::park_timeout(IDLE);
            continue;
        }
        let want = place + LEAD;
        // Far behind, or ahead because the player went back: move the decoder instead of decoding on to it.
        if want - at > JUMP || at - want > BEHIND {
            let to = Time::new(want.max(0.0) as u64, want.max(0.0).fract());
            match d.format.seek(SeekMode::Coarse, SeekTo::Time { time: to, track_id: Some(d.track) }) {
                Ok(seeked) => {
                    d.decoder.reset();
                    at = d.time_base.map_or(want, |base| {
                        let time = base.calc_time(seeked.actual_ts);
                        time.seconds as f64 + time.frac
                    });
                }
                // Past the end of the file: there is nothing to hear there, and nothing to decode. The decoder waits as if it
                // were at that place, so a player that goes back is followed by a seek again.
                Err(Error::SeekError(_)) => at = want,
                // A file that can't be moved in can't be followed after a jump.
                Err(error) => return Err(format!("it can't be moved to another place ({error})")),
            }
        }
        if at >= want {
            thread::park_timeout(BUSY);
            continue;
        }
        let packet = match d.format.next_packet() {
            Ok(packet) => packet,
            // The end of the file: nothing more to hear until the player goes back, which a seek follows. The decoder
            // counts as being where the player is, so it waits there and doesn't ask again.
            Err(Error::IoError(_)) => {
                at = at.max(want);
                *lock(&shared.decoded) = at;
                continue;
            }
            Err(Error::ResetRequired) => return Err("the file changed its sound".into()),
            Err(error) => return Err(format!("reading it failed ({error})")),
        };
        if packet.track_id() != d.track {
            continue;
        }
        match d.decoder.decode(&packet) {
            Ok(decoded) => {
                let spec = *decoded.spec();
                let frames = decoded.frames();
                let channels = spec.channels.count().max(1);
                let buffer = buffer.get_or_insert_with(|| SampleBuffer::new(decoded.capacity() as u64, spec));
                if buffer.capacity() < frames * channels {
                    *buffer = SampleBuffer::new(decoded.capacity() as u64, spec);
                }
                buffer.copy_interleaved_ref(decoded);
                stereo.clear();
                for frame in buffer.samples().chunks_exact(channels) {
                    let left = frame[0];
                    stereo.extend_from_slice(&[left, frame.get(1).copied().unwrap_or(left)]);
                }
                tap.write(&stereo);
                at += frames as f64 / f64::from(d.rate);
                *lock(&shared.decoded) = at;
            }
            // A damaged packet is skipped; the music goes on.
            Err(Error::DecodeError(_)) => {}
            Err(error) => return Err(format!("decoding it failed ({error})")),
        }
    }
    Ok(())
}
