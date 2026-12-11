//! Agent Raft video plank: local ffmpeg tools with a path jail, time limits and tiny JSON answers.

pub mod audio;
pub mod edit;
pub mod errors;
pub mod ffmpeg;
pub mod paths;
pub mod probe;
pub mod qc;
pub mod recipe;
pub mod schema;
pub mod server;
pub mod sheet;
pub mod tree;

pub use paths::Root;
pub use server::VideoServer;
