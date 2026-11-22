use bounded_exec::{
    CommandSpec, Completion, EnvironmentMode, ExecutionLimits, ExecutionOutput, Input,
    OutcomePolicy, RunRequest, TerminationScope,
};
use serde_json::Value;
use std::path::PathBuf;

pub const DIVE_REVISION: &str = "0fc00914b7cd93d88e97e5d7d66aac805c06228b";
pub const TIMEOUT_MS: u64 = 20_000;
pub const STREAM_MAX_BYTES: usize = 64 * 1024;
const STDIN_MAX_BYTES: usize = 1; // Input::Null admits no caller bytes.
const TEARDOWN_MS: u64 = 1_000;
const POLL_MS: u64 = 10;
const VALID: i32 = 0;
const INVALID: i32 = 1;
const UNSUPPORTED: i32 = 3;
const SCHEMA_VERSION: u64 = 4;
pub const MODEL: &str = "RaftReadIndexWindow.tla";
pub const CONFIG: &str = "RaftReadIndexWindow.cfg";
pub const TRACE: &str = "sample.json";
pub const ARGV: [&str; 14] = [
    "validate-trace",
    MODEL,
    "--config",
    CONFIG,
    "--trace",
    TRACE,
    "--compat=tlc",
    "--sample",
    "--seed",
    "0",
    "--fp",
    "0",
    "--output",
    "json",
];

// r[impl tracelab.raft-window.checker]
pub fn run(program: PathBuf, root: PathBuf) -> Result<ExecutionOutput, Box<dyn std::error::Error>> {
    let output = bounded_exec::run(RunRequest {
        command: CommandSpec {
            program,
            args: ARGV.into_iter().map(Into::into).collect(),
            current_dir: root,
            environment_mode: EnvironmentMode::Clear,
            environment: Vec::new(),
            input: Input::Null,
        },
        limits: ExecutionLimits {
            timeout_ms: TIMEOUT_MS,
            stdin_max_bytes: STDIN_MAX_BYTES,
            stdout_max_bytes: STREAM_MAX_BYTES,
            stderr_max_bytes: STREAM_MAX_BYTES,
            poll_interval_ms: POLL_MS,
            teardown_timeout_ms: TEARDOWN_MS,
        },
        termination_scope: TerminationScope::ProcessGroup,
        outcome_policy: OutcomePolicy::new(vec![VALID, INVALID, UNSUPPORTED], true, true)
            .map_err(|_| "invalid checker exit policy")?,
    })?;
    Ok(output)
}

pub fn classify(output: &ExecutionOutput) -> Result<&'static str, &'static str> {
    if output.completion != Completion::Exited || output.signal.is_some() {
        return Err("checker-interrupted");
    }
    if output.stdout.truncated || output.stderr.truncated {
        return Err("checker-output-bound");
    }
    classify_report(output.exit_code, &output.stdout.bytes)
}

fn classify_report(code: Option<i32>, bytes: &[u8]) -> Result<&'static str, &'static str> {
    let report: Value = serde_json::from_slice(bytes).map_err(|_| "checker-report-syntax")?;
    if report["schema_version"] != SCHEMA_VERSION
        || report["command"] != "validate-trace"
        || report["validation_goal"] != "sample"
        || report
            .get("validation_completed")
            .is_some_and(|value| value != true)
        || report.get("error").is_some()
    {
        return Err("checker-report-identity");
    }
    match (code, report["result"].as_str()) {
        (Some(VALID), Some("valid")) => Ok("valid"),
        (Some(INVALID), Some("invalid")) if report["failure"].is_object() => Ok("invalid"),
        (Some(UNSUPPORTED), Some("unsupported")) if report["unsupported"].is_string() => {
            Ok("unsupported")
        }
        _ => Err("checker-verdict-mismatch"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify tracelab.raft-window.checker]
    #[test]
    fn process_and_report_must_agree() {
        let valid = br#"{"schema_version":4,"command":"validate-trace","validation_goal":"sample","result":"valid"}"#;
        let invalid = br#"{"schema_version":4,"command":"validate-trace","validation_goal":"sample","result":"invalid","failure":{"check":"next"}}"#;
        let error = br#"{"schema_version":4,"command":"validate-trace","validation_completed":false,"error":{"kind":"interrupted"}}"#;
        assert_eq!(classify_report(Some(VALID), valid), Ok("valid"));
        assert_eq!(classify_report(Some(INVALID), invalid), Ok("invalid"));
        assert_eq!(
            classify_report(Some(VALID), invalid),
            Err("checker-verdict-mismatch")
        );
        assert_eq!(
            classify_report(Some(VALID), error),
            Err("checker-report-identity")
        );
    }
}
