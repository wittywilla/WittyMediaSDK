//! The visualizer slot of the client. The module ships effects as data (`effects.json`, WGSL, transitions and the flash
//! guard); this crate listens, decides, draws them with wgpu, and, where there is no GPU or the machine is weak, draws
//! plain bars instead (VIS-022). No code of the module runs here.

mod data;
mod follow;
mod gpu;
mod session;
pub mod skyline;

pub use data::{Effect, Guard, Pack, Transition};
pub use follow::{Follow, Follower, MediaSource};
pub use gpu::Renderer;
pub use session::{Fading, Hearing, Plan, Session, TRANSITION_SECONDS};
pub use witty_visualizer_core as core;
