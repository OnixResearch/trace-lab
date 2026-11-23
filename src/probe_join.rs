pub mod joiner;
pub mod types;

#[cfg(test)]
mod tests;

pub const DEFAULT_PROBE_JOIN_FIXTURE: &[u8] =
    include_bytes!("../fixtures/probe-span-join/default_join.json");

pub use joiner::{JoinFlags, evaluate};
pub use types::{PROBE_JOIN_INPUT_MAX_BYTES, parse_bundle};
