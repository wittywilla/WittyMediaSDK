//! The visualizer slot of the client. The module ships effects as data (`effects.json`, WGSL and transitions); what is
//! decided (which effect, the controls, the settings) is the core's [`core::stage::Stage`], the flash guard's passes are
//! compiled into the core, and this crate listens and draws them with wgpu. Nothing is drawn that did not go through the
//! guard, and the guard is only trusted once it has proved itself on this graphics card: where it can't, there is no
//! picture at all. No code of the module runs here.

mod data;
mod follow;
mod gpu;

pub use data::Pack;
pub use follow::{Follow, Follower, MediaSource};
pub use gpu::Renderer;
pub use witty_visualizer_core as core;
