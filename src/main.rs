mod checker;
mod mapping;
mod packed;

use std::ffi::{OsStr, OsString};
use std::fs::{DirBuilder, File};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};

const USAGE: &str = "usage: trace-lab {validate-aspen-read-window|validate-aspen-guard-control} CAPTURE CAPTURE_B3 MODEL MODEL_B3 CONFIG CONFIG_B3 DIVE DIVE_B3 NEW_OUTPUT_DIR";
const MODEL_MAX_BYTES: usize = 32 * 1024;
const CONFIG_MAX_BYTES: usize = 4 * 1024;
const CHECKER_MAX_BYTES: usize = 128 * 1024 * 1024;

type Result<T, E = Box<dyn std::error::Error>> = std::result::Result<T, E>;

fn main() -> ExitCode {
    match request() {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("trace-lab: {error}");
            ExitCode::from(2)
        }
    }
}

fn request() -> Result<u8> {
    let mut args = std::env::args_os().skip(1);
    let arm = match args.next().as_ref().and_then(|value| value.to_str()) {
        Some("validate-aspen-read-window") => mapping::Arm::Observed,
        Some("validate-aspen-guard-control") => mapping::Arm::GuardControl,
        _ => return Err(USAGE.into()),
    };
    let [
        capture,
        capture_digest,
        model,
        model_digest,
        config,
        config_digest,
        dive,
        dive_digest,
        out,
    ]: [OsString; 9] = args
        .take(10)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| USAGE)?;
    let capture = selected_bytes(&capture, &capture_digest, mapping::CAPTURE_MAX_BYTES)?;
    let model = selected_bytes(&model, &model_digest, MODEL_MAX_BYTES)?;
    let config = selected_bytes(&config, &config_digest, CONFIG_MAX_BYTES)?;
    let binary = selected_checker(&dive, &dive_digest)?;

    // A fresh, private directory prevents stale reports or overwriting an earlier run.
    DirBuilder::new().mode(0o700).create(&out)?;
    let root = Path::new(&out).canonicalize()?;
    std::fs::write(root.join("capture.preserves"), &capture)?;
    std::fs::write(root.join(checker::MODEL), model)?;
    std::fs::write(root.join(checker::CONFIG), config)?;
    let mut result = json!({
        "schema": "trace-lab.aspen-read-window-check.v1",
        "arm": arm.name(),
        "capture_blake3": capture_digest.to_str(),
        "model_blake3": model_digest.to_str(),
        "config_blake3": config_digest.to_str(),
        "checker_blake3": dive_digest.to_str(),
        "selected_checker_revision": checker::DIVE_REVISION,
        "checker_argv": checker::ARGV,
        "checker_timeout_ms": checker::TIMEOUT_MS,
        "checker_stream_max_bytes": checker::STREAM_MAX_BYTES,
        "scope": "selected finite sample only; not source authentication, replay, or qualification"
    });
    let sample = match mapping::map(&capture, arm) {
        Ok(sample) => serde_json::to_vec(&sample)?,
        Err(issue) => return finish(&root, &mut result, "mapping-unsupported", Some(issue), 3),
    };
    result["sample_blake3"] = json!(blake3::hash(&sample).to_hex().as_str());
    std::fs::write(root.join(checker::TRACE), sample)?;

    // Linux gives the child the already-opened file whose bytes were measured.
    let program = PathBuf::from(format!(
        "/proc/{}/fd/{}",
        std::process::id(),
        binary.as_raw_fd()
    ));
    let output = match checker::run(program, root.clone()) {
        Ok(output) => output,
        Err(error) => {
            eprintln!("checker: {error}");
            return finish(
                &root,
                &mut result,
                "checker-error",
                Some("runner-failure"),
                2,
            );
        }
    };
    drop(binary);
    result["checker_exit"] = json!(output.exit_code);
    result["checker_signal"] = json!(output.signal);
    result["checker_stdout_observed_bytes"] = json!(output.stdout.observed_bytes);
    result["checker_stderr_observed_bytes"] = json!(output.stderr.observed_bytes);
    result["checker_stdout_blake3"] = json!(blake3::hash(&output.stdout.bytes).to_hex().as_str());
    result["checker_stderr_blake3"] = json!(blake3::hash(&output.stderr.bytes).to_hex().as_str());
    std::fs::write(root.join("dive.stdout"), &output.stdout.bytes)?;
    std::fs::write(root.join("dive.stderr"), &output.stderr.bytes)?;
    match checker::classify(&output) {
        Ok("valid") => finish(&root, &mut result, "valid", None, 0),
        Ok("invalid") => finish(&root, &mut result, "invalid", None, 1),
        Ok("unsupported") => finish(&root, &mut result, "checker-unsupported", None, 3),
        Ok(_) => Err("unhandled-checker-result".into()),
        Err(issue) => finish(&root, &mut result, "checker-error", Some(issue), 2),
    }
}

fn finish(
    root: &Path,
    result: &mut Value,
    verdict: &str,
    issue: Option<&str>,
    exit: u8,
) -> Result<u8> {
    result["verdict"] = json!(verdict);
    result["issue"] = json!(issue);
    std::fs::write(root.join("run.json"), serde_json::to_vec_pretty(result)?)?;
    println!("{verdict}");
    Ok(exit)
}

fn selected_file(path: &OsStr, maximum: usize) -> Result<File> {
    let path = Path::new(path);
    if !std::fs::metadata(path)?.is_file() {
        return Err("selected input is not a regular file".into());
    }
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > maximum as u64 {
        return Err("selected input is not a bounded regular file".into());
    }
    Ok(file)
}

fn matches_digest(digest: &OsStr, actual: blake3::Hash) -> Result<()> {
    match digest.to_str() {
        Some(expected) if packed::is_digest(expected) && actual.to_hex().as_str() == expected => {
            Ok(())
        }
        _ => Err("selected input digest mismatch".into()),
    }
}

fn selected_bytes(path: &OsStr, digest: &OsStr, maximum: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    selected_file(path, maximum)?
        .take(maximum as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > maximum {
        return Err("selected input exceeds its bound".into());
    }
    matches_digest(digest, blake3::hash(&bytes))?;
    Ok(bytes)
}

fn selected_checker(path: &OsStr, digest: &OsStr) -> Result<File> {
    let mut file = selected_file(path, CHECKER_MAX_BYTES)?;
    let mut hasher = blake3::Hasher::new();
    let bytes = io::copy(
        &mut (&mut file).take(CHECKER_MAX_BYTES as u64 + 1),
        &mut hasher,
    )?;
    if bytes > CHECKER_MAX_BYTES as u64 {
        return Err("selected checker exceeds its bound".into());
    }
    matches_digest(digest, hasher.finalize())?;
    Ok(file)
}
