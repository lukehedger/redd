//! Command-line arguments (SPEC §1).

use std::path::PathBuf;

use clap::{Parser, ValueEnum};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    Text,
    Json,
}

/// Score how ready a repository is for AI agents to work on it safely and
/// correctly at full autonomy.
#[derive(Debug, Parser)]
#[command(
    name = "redd",
    version,
    about,
    after_help = "Exit codes: 0 success, 1 below --min, 2 usage or config error, 3 internal error."
)]
pub struct Args {
    /// Repo root to score.
    #[arg(default_value = ".")]
    pub path: PathBuf,

    /// Output format.
    #[arg(long, value_enum, default_value_t = Format::Text)]
    pub format: Format,

    /// Exit non-zero below this score (0-100) or tier (e.g. review-me-more).
    #[arg(long, value_name = "PCT|TIER")]
    pub min: Option<String>,

    /// Use this criteria set instead of the built-in one.
    #[arg(long, value_name = "FILE")]
    pub criteria: Option<PathBuf>,

    /// Show evidence and a fix hint for every criterion.
    #[arg(long)]
    pub explain: bool,

    /// Plain output.
    #[arg(long)]
    pub no_color: bool,
}
