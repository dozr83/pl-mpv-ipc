//! JSON IPC client and subtitle overlay helpers for mpv.
//!
//! The low-level client connects to an existing mpv process. `start_probe`
//! starts a hidden mpv process, connects to it, and returns a `ProbeSession`.

mod ass;
mod client;
mod endpoint;
mod error;
mod subtitle;
mod subtitle_layout;

pub use ass::{AssAlign, AssText};
pub use client::MpvClient;
pub use endpoint::endpoint;
pub use error::{MpvIpcError, MpvIpcResult};
pub use pl_subtitle_text::DetectedLang;
pub use subtitle::{start_probe, ProbeSession, SubtitleCandidate, SubtitleProbe};
pub use subtitle_layout::{max_spacer, SubtitleLayout, SubtitleStyle};
