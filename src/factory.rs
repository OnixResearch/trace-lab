pub mod metrics;
pub mod redact;
pub mod types;

#[cfg(test)]
mod tests;

pub const DEFAULT_FACTORY_FIXTURE: &[u8] =
    include_bytes!("../fixtures/factory-health-capture/default_runs.json");

pub use metrics::evaluate;
pub use types::{FACTORY_INPUT_MAX_BYTES, parse_bundle};
