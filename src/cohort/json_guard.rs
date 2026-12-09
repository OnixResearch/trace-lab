pub use trace_lab::common::{Issue, Result};

/// Scans an RFC-8259 JSON payload before `serde_json::from_slice::<Value>` to reject
/// duplicate object keys (including unicode-escaped equivalents), excessive nesting
/// depth, trailing tokens, and `/home/` host-path leaks in any decoded string.
pub fn validate_json_payload(bytes: &[u8]) -> Result<()> {
    trace_lab::common::validate_json_strict(bytes, true)
}
