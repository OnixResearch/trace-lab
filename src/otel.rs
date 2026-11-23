pub mod layout;
pub mod types;

#[cfg(test)]
mod tests;

pub const DEFAULT_OTEL_FIXTURE: &[u8] =
    include_bytes!("../fixtures/otel-store-benchmark/default_sample.json");

pub use layout::evaluate;
pub use types::{OTEL_INPUT_MAX_BYTES, parse_bundle};
