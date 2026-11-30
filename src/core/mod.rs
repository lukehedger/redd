//! The functional core: pure, deterministic, no I/O.
//!
//! Everything here works on values handed in by the shell. Nothing in this
//! module touches the filesystem, the environment, the clock or stdout.

pub mod checks;
pub mod criteria;
pub mod level;
pub mod report;
pub mod score;
pub mod snapshot;
pub mod tier;

pub use criteria::Criterion;
pub use level::Level;
pub use report::{Item, Report, assemble, evaluate, evaluate_one};
pub use snapshot::{File, Snapshot};
pub use tier::Tier;
