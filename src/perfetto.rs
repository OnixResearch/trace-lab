pub mod exporter;
pub mod types;

#[cfg(test)]
mod tests;

pub const DEFAULT_PERFETTO_FIXTURE: &[u8] =
    include_bytes!("../fixtures/perfetto-browse-compare/default_run.json");

pub use exporter::evaluate;
pub use types::{PERFETTO_INPUT_MAX_BYTES, parse_bundle};
