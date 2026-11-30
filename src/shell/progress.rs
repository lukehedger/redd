//! A one-line progress indicator on stderr, for slow runs on large repos.
//!
//! It stays silent unless stderr is a terminal, shows nothing until a run has
//! taken [`DELAY`], and redraws at most once per [`REFRESH`]. It never touches
//! stdout, so the report stays deterministic and pipeable.

use std::io::{self, IsTerminal, Write};
use std::time::{Duration, Instant};

/// How long a run must take before the indicator appears.
pub const DELAY: Duration = Duration::from_millis(250);

/// Minimum time between redraws.
pub const REFRESH: Duration = Duration::from_millis(100);

/// Erases the current terminal line and returns the cursor to its start.
const CLEAR: &str = "\r\x1b[2K";

pub struct Progress {
    enabled: bool,
    start: Instant,
    last_draw: Option<Instant>,
}

impl Progress {
    /// Shows progress only when stderr is a terminal.
    pub fn start() -> Self {
        Progress {
            enabled: io::stderr().is_terminal(),
            start: Instant::now(),
            last_draw: None,
        }
    }

    /// Called as each file is read.
    pub fn file(&mut self, count: usize) {
        self.draw(|| files_line(count));
    }

    /// Called before criterion `index` (0-based) of `total` is evaluated.
    pub fn check(&mut self, index: usize, total: usize, id: &str) {
        self.draw(|| check_line(index, total, id));
    }

    /// Erases the indicator, if it was drawn. Call before writing the report.
    pub fn finish(&mut self) {
        if self.last_draw.take().is_some() {
            let _ = io::stderr().write_all(CLEAR.as_bytes());
        }
    }

    fn draw(&mut self, line: impl FnOnce() -> String) {
        if !self.enabled {
            return;
        }
        let now = Instant::now();
        if should_draw(now - self.start, self.last_draw.map(|t| now - t)) {
            self.last_draw = Some(now);
            let mut err = io::stderr().lock();
            let _ = write!(err, "{CLEAR}{}", line());
            let _ = err.flush();
        }
    }
}

impl Drop for Progress {
    /// Leaves a clean line if the run ends early, e.g. with an error message.
    fn drop(&mut self) {
        self.finish();
    }
}

/// Draw once the run is older than [`DELAY`] and the last draw, if any, is
/// older than [`REFRESH`].
fn should_draw(elapsed: Duration, since_last: Option<Duration>) -> bool {
    elapsed >= DELAY && since_last.is_none_or(|d| d >= REFRESH)
}

fn files_line(count: usize) -> String {
    format!("Reading files… {}", group_thousands(count))
}

fn check_line(index: usize, total: usize, id: &str) -> String {
    format!("Checking {}/{total}  {id}", index + 1)
}

fn group_thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn waits_for_delay_then_throttles() {
        assert!(!should_draw(MS(249), None));
        assert!(should_draw(MS(250), None));
        assert!(!should_draw(MS(400), Some(MS(99))));
        assert!(should_draw(MS(400), Some(MS(100))));
    }

    #[test]
    fn lines() {
        assert_eq!(files_line(18_402), "Reading files… 18,402");
        assert_eq!(
            check_line(6, 22, "arch.functional-core"),
            "Checking 7/22  arch.functional-core"
        );
    }

    #[test]
    fn thousands() {
        assert_eq!(group_thousands(0), "0");
        assert_eq!(group_thousands(999), "999");
        assert_eq!(group_thousands(1_000), "1,000");
        assert_eq!(group_thousands(1_234_567), "1,234,567");
    }

    #[test]
    fn disabled_progress_writes_nothing_and_finish_is_idempotent() {
        let mut p = Progress {
            enabled: false,
            start: Instant::now() - MS(1_000),
            last_draw: None,
        };
        p.file(1);
        p.check(0, 1, "x");
        assert!(p.last_draw.is_none());
        p.finish();
        p.finish();
    }
}
