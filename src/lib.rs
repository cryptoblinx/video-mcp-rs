//! Agent Raft video plank: local ffmpeg tools with path jail and tiny JSON results.

pub mod ffmpeg;
pub mod paths;
pub mod server;

pub use paths::Root;
pub use server::VideoServer;
