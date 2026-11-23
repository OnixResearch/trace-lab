pub mod benchmark;
pub mod index;
pub mod json_guard;
pub mod split;
pub mod types;

#[cfg(test)]
mod tests;

pub const DEFAULT_COHORT_FIXTURE: &[u8] =
    include_bytes!("../fixtures/failed-trace-cohort/default_cohort.json");

pub use benchmark::evaluate;
pub use types::{COHORT_INPUT_MAX_BYTES, parse_bundle};
