pub mod regex_nfa;
pub mod sha256;
pub mod store;
pub mod types;

#[cfg(test)]
mod tests;

pub const DEFAULT_TRAJECTORY_FIXTURE: &[u8] =
    include_bytes!("../fixtures/trajectory-store-benchmark/default_220_turns.json");

pub use store::evaluate_with_config;
pub use types::{TRAJECTORY_INPUT_MAX_BYTES, TrajectoryStoreConfig, parse_bundle};
