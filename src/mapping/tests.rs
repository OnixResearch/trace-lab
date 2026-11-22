use super::*;

const CHECKPOINT: &str = "<leader-boundary \"node-b\" 2 1 1 0 0 0>";
const COMMITTED: &str = "<leader-boundary \"node-b\" 2 2 2 2 2 2>";

fn content_ref(byte: char) -> String {
    format!(
        "\"blake3:{}\"",
        byte.to_string().repeat(blake3::OUT_LEN * 2)
    )
}

fn packet(ack_sender: &str, ack_request: char, current: u64) -> Vec<u8> {
    let [group, membership, earlier, retry, write, read, receipt] =
        ['0', '1', '2', '3', '4', '5', '6'].map(content_ref);
    let ack_request = content_ref(ack_request);
    let packet = format!(
        r#"<{SCHEMA} {group} {membership} ["node-a" "node-b" "node-c"] [
        <earlier-write-ack <leader-boundary "node-a" 1 1 1 1 1 1> <proposal-outcome {earlier} "committed" 1 {receipt}>>
        <leader-checkpoint {CHECKPOINT}>
        <read-retry {CHECKPOINT} <read-outcome {retry} "linearizable" "retryable" 0 {receipt}>>
        <new-commit {COMMITTED} <proposal-outcome {write} "committed" 2 {receipt}> {receipt}>
        <read-started {COMMITTED} {read} 2 2 ["node-b"]>
        <quorum-read-current {COMMITTED} <read-ack "{ack_sender}" "node-b" 2 {ack_request} {receipt}> <read-outcome {read} "linearizable" "current" {current} {receipt}>>]>"#
    );
    let value = preserves::read_iovalue_text(&packet, false).expect("parse test trace");
    preserves::write_iovalue_packed(&value, false).expect("pack test trace")
}

// r[verify tracelab.raft-window.mapping]
#[test]
fn keeps_observed_quorum_and_acknowledged_index() {
    let mapped = map(&packet("node-a", '5', 2), Arm::Observed).unwrap();
    let states = &mapped["states"];
    assert_eq!(states[0]["values"]["priorAcknowledged"], 1);
    assert_eq!(states[1]["values"]["phase"], "retryable");
    assert_eq!(states[3]["values"]["readAcks"], json!({"set":["B"]}));
    assert_eq!(states[4]["values"]["readAcks"], json!({"set":["B", "A"]}));
    assert_eq!(states[4]["values"]["observedIndex"], 2);
}

#[test]
fn rejects_mismatched_and_incomplete_observations() {
    assert_eq!(
        map(&packet("node-a", '6', 2), Arm::Observed),
        Err("ack-request-binding")
    );
    assert_eq!(
        map(&packet("node-b", '5', 2), Arm::Observed),
        Err("ack-voter-binding")
    );
    let mut packed = packet("node-a", '5', 2);
    assert!(packed.pop().is_some());
    assert_eq!(map(&packed, Arm::Observed), Err(SCHEMA));
    assert_eq!(
        map(&[0; CAPTURE_MAX_BYTES + 1], Arm::Observed),
        Err("capture-byte-bound")
    );
}

#[test]
fn does_not_repair_an_observed_stale_index() {
    let mapped = map(&packet("node-a", '5', 0), Arm::Observed).unwrap();
    assert_eq!(mapped["states"][4]["values"]["observedIndex"], 0);
}

#[test]
fn arm_selection_cannot_relabel_a_clean_capture() {
    assert_eq!(
        map(&packet("node-a", '5', 2), Arm::GuardControl),
        Err(GUARD_CONTROL_SCHEMA)
    );
}
