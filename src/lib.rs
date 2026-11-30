//! `redd` scores how ready a repository is for AI agents to work on it
//! safely and correctly at full autonomy.
//!
//! - [`core`]: pure parsing, checks and scoring over an in-memory snapshot.
//! - [`shell`]: CLI, filesystem and output.

pub mod core;
pub mod shell;
