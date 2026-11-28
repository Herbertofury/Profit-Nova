use serde_json::{Value, json};
use std::{fs, process::Command};

fn base() -> Value {
    serde_json::from_str(include_str!("../examples/clip-campaign-review.json")).unwrap()
}

fn observed(packet: &Value, fixture: &str, want: &str) {
    let root = std::env::temp_dir().join(format!(
        "profit-nova-campaign-{}-{fixture}",
        std::process::id()
    ));
    fs::create_dir(&root).unwrap();
    let input = root.join("packet.json");
    let bytes = serde_json::to_vec(packet).unwrap();
    fs::write(&input, &bytes).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_profit-nova"))
        .args(["review-campaign", "packet.json"])
        .current_dir(&root)
        .output()
        .unwrap();
    let untouched = fs::read(&input).unwrap() == bytes && fs::read_dir(&root).unwrap().count() == 1;
    fs::remove_file(&input).unwrap();
    fs::remove_dir(&root).unwrap();
    assert!(untouched);
    assert!(out.status.success() && out.stderr.is_empty());
    let actual: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        actual,
        json!({
            "schemaVersion": 1, "decision": want,
            "reviewBasis": "local-attestations-not-provider-verified",
            "providerContacted": false, "submissionPerformed": false, "payoutVerified": false
        })
    );
}

#[test]
fn timing_is_inclusive_and_missing_or_future_publication_is_unconfirmed() {
    let mut p = base();
    observed(&p, "29", "within-recorded-window");
    p["asOfUnix"] = json!(1800001800_u64);
    observed(&p, "30", "within-recorded-window");
    p["asOfUnix"] = json!(1800001860_u64);
    observed(&p, "31", "submission-window-expired");
    p["publication"]["timestampEvidenceId"] = Value::Null;
    observed(&p, "missing-time-proof", "publication-time-unconfirmed");
    p["publication"]["timestampEvidenceId"] = json!("evidence");
    p["publication"]["publishedAtUnix"] = json!(1800001900_u64);
    observed(&p, "future", "publication-time-unconfirmed");
}

#[test]
fn rights_approval_and_post_bind_to_exact_revision_and_destination() {
    let mut p = base();
    let others = json!("another-account");
    p["publication"]["destination"]["accountId"] = others;
    observed(&p, "switched-account", "publication-scope-mismatch");
    p = base();
    p["clipRevisionSha256"] = json!("c".repeat(64));
    observed(&p, "new-revision", "needs-matching-draft-approval");
    p = base();
    p["draftApproval"] = Value::Null;
    observed(&p, "draft-pending", "needs-matching-draft-approval");
    p = base();
    p["rights"]["destination"]["platform"] = json!("x");
    observed(&p, "wrong-platform", "rights-scope-mismatch");
    p = base();
    p["rights"]["campaignId"] = json!("other-campaign");
    observed(&p, "wrong-campaign", "rights-scope-mismatch");
    p = base();
    p["rights"]["expiresAtUnix"] = p["asOfUnix"].clone();
    observed(&p, "expired-rights", "rights-outside-window");
}

#[test]
fn known_receipt_never_prompts_resubmission_or_implies_payment() {
    let mut p = base();
    let mut record = json!({
        "campaignId": "synthetic-clipping", "platform": "youtube",
        "postId": "fixture-post", "receiptId": "recorded-fact"
    });
    p["recordedSubmissions"] = json!([record]);
    observed(&p, "retry", "already-recorded");
    record["campaignId"] = json!("different-campaign");
    p["recordedSubmissions"] = json!([record]);
    observed(&p, "duplicate-campaign", "conflicting-post-record");
    p["recordedSubmissions"] = json!([record, record]);
    observed(&p, "duplicate-receipt", "conflicting-post-record");
}
