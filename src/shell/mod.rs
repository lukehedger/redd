//! The imperative shell: arguments, filesystem, output, exit codes.

use std::ffi::OsString;
use std::io::{self, IsTerminal, Write};
use std::panic::{self, AssertUnwindSafe};
use std::process::ExitCode;

use clap::Parser;

use crate::core::{criteria, evaluate, tier};

pub mod cli;
pub mod fs;
pub mod render;

use cli::{Args, Format};

pub const EXIT_BELOW_MIN: u8 = 1;
pub const EXIT_USAGE: u8 = 2;
pub const EXIT_INTERNAL: u8 = 3;

enum Failure {
    Usage(String),
    Internal(String),
}

/// Entry point. Panics become exit code 3.
pub fn main() -> ExitCode {
    let argv: Vec<OsString> = std::env::args_os().collect();
    match panic::catch_unwind(AssertUnwindSafe(|| run(argv))) {
        Ok(code) => code,
        Err(_) => {
            eprintln!("redd: internal error");
            ExitCode::from(EXIT_INTERNAL)
        }
    }
}

fn run(argv: Vec<OsString>) -> ExitCode {
    let args = match Args::try_parse_from(argv) {
        Ok(a) => a,
        Err(e) => {
            let _ = e.print();
            return if e.use_stderr() {
                ExitCode::from(EXIT_USAGE)
            } else {
                ExitCode::SUCCESS
            };
        }
    };
    match execute(&args) {
        Ok(code) => code,
        Err(Failure::Usage(msg)) => {
            eprintln!("redd: {msg}");
            ExitCode::from(EXIT_USAGE)
        }
        Err(Failure::Internal(msg)) => {
            eprintln!("redd: internal error: {msg}");
            ExitCode::from(EXIT_INTERNAL)
        }
    }
}

fn use_color(args: &Args) -> bool {
    let no_color_env = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
    !args.no_color && !no_color_env && args.format == Format::Text && io::stdout().is_terminal()
}

fn execute(args: &Args) -> Result<ExitCode, Failure> {
    let min = args
        .min
        .as_deref()
        .map(tier::parse_min)
        .transpose()
        .map_err(Failure::Usage)?;

    let (label, src) = match &args.criteria {
        Some(p) => {
            let src = std::fs::read_to_string(p).map_err(|e| {
                Failure::Usage(format!("cannot read criteria file {}: {e}", p.display()))
            })?;
            (p.display().to_string(), src)
        }
        None => (
            "built-in criteria".to_string(),
            criteria::BUILTIN.to_string(),
        ),
    };
    let criteria = criteria::parse(&src).map_err(|e| Failure::Usage(format!("{label}: {e}")))?;

    if !args.path.is_dir() {
        return Err(Failure::Usage(format!(
            "not a directory: {}",
            args.path.display()
        )));
    }
    let root = args
        .path
        .canonicalize()
        .map_err(|e| Failure::Usage(format!("cannot resolve {}: {e}", args.path.display())))?;
    let snapshot = fs::snapshot(&root)
        .map_err(|e| Failure::Internal(format!("reading {}: {e}", root.display())))?;

    let report = evaluate(&snapshot, &criteria);
    let out = match args.format {
        Format::Text => render::text(
            &report,
            &args.path.display().to_string(),
            args.explain,
            use_color(args),
        ),
        Format::Json => render::json(&report, &root.to_string_lossy()),
    };
    // A closed pipe (e.g. `redd | head`) is not an error worth reporting.
    let _ = io::stdout().lock().write_all(out.as_bytes());

    if min.is_some_and(|m| report.score.value < m) {
        return Ok(ExitCode::from(EXIT_BELOW_MIN));
    }
    Ok(ExitCode::SUCCESS)
}
