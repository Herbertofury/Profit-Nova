use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::{SystemTime, UNIX_EPOCH},
};

const PRIVATE: &str = "private-fixture-only-contact@example.invalid";

struct Fixture(PathBuf);
impl Fixture {
    fn new(label: &str) -> Self {
        let root = env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("profit-nova-render-{}-{label}", std::process::id()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
    fn path(&self, leaf: &str) -> PathBuf {
        self.0.join(leaf)
    }
    fn packet(&self, value: &Value) {
        fs::write(self.path("rights.json"), serde_json::to_vec(value).unwrap()).unwrap();
    }
    fn assert_no_stage(&self) {
        assert!(!fs::read_dir(&self.0).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".profit-nova-clip-")
        }));
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}
fn packet(sha: &str) -> Value {
    let timestamp = now();
    json!({
        "schemaVersion": 1,
        "campaignId": "private-fixture-campaign",
        "sourceAssetSha256": sha,
        "destination": {"platform":"youtube","accountId":"private-fixture-account"},
        "startMs": 2250,
        "endMs": 3750,
        "rights":{
            "evidenceId":"private-fixture-evidence",
            "campaignId": "private-fixture-campaign",
            "sourceAssetSha256":sha,
            "destination":{"platform":"youtube","accountId":"private-fixture-account"},
            "localRenderAllowed":true,
            "monetizationAllowed":true,
            "validFromUnix":timestamp - 3,
            "reviewedAtUnix":timestamp - 1,
            "expiresAtUnix":timestamp + 600,
            "approvedStartMs":2000,
            "approvedEndMs":4000
        }
    })
}
fn cli(f: &Fixture, source: &str, destination: &str, ffmpeg: &Path, ffprobe: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_profit-nova"))
        .current_dir(&f.0)
        .args([
            "render-clip",
            "rights.json",
            source,
            destination,
            "--ffmpeg",
        ])
        .arg(ffmpeg)
        .arg("--ffprobe")
        .arg(ffprobe)
        .output()
        .unwrap()
}
fn denied(output: Output, expected: &str) {
    let log = String::from_utf8(output.stderr).unwrap();
    assert!(!output.status.success(), "unexpected success");
    assert!(output.stdout.is_empty());
    assert!(log.contains(expected), "{log}");
    assert!(!log.contains("private-fixture"), "{log}");
}

#[test]
fn fails_closed_before_tool_launch_for_unreviewed_slice_and_wrong_bytes() {
    let f = Fixture::new("preflight");
    let dummy = f.path("missing");
    let baseline = packet(&"a".repeat(64));
    let cases = [
        (
            "localRenderAllowed",
            json!(false),
            "local rights do not cover",
        ),
        (
            "monetizationAllowed",
            json!(false),
            "local rights do not cover",
        ),
        ("expiresAtUnix", json!(now()), "expired"),
        ("reviewedAtUnix", json!(now() + 60), "future-dated"),
        ("approvedStartMs", json!(2251), "local rights do not cover"),
        ("approvedEndMs", json!(3749), "local rights do not cover"),
        (
            "campaignId",
            json!("private-fixture-other"),
            "local rights do not cover",
        ),
        (
            "destination",
            json!({"platform":"x","accountId":"private-fixture-account"}),
            "local rights do not cover",
        ),
        (
            "sourceAssetSha256",
            json!("b".repeat(64)),
            "local rights do not cover",
        ),
    ];
    for (key, invalid, why) in cases {
        let mut p = baseline.clone();
        p["rights"][key] = invalid;
        f.packet(&p);
        denied(cli(&f, "never-open.mp4", "new.mp4", &dummy, &dummy), why);
    }
    let mut p = baseline.clone();
    p["endMs"] = json!(62_251);
    f.packet(&p);
    denied(
        cli(&f, "never-open.mp4", "new.mp4", &dummy, &dummy),
        "clip interval",
    );
    f.packet(&baseline);
    fs::write(f.path("source.mp4"), "wrong input").unwrap();
    #[cfg(windows)]
    let (ffmpeg, ffprobe) = (f.path("ffmpeg.exe"), f.path("ffprobe.exe"));
    #[cfg(not(windows))]
    let (ffmpeg, ffprobe) = (f.path("ffmpeg"), f.path("ffprobe"));
    fs::write(&ffmpeg, "not a program and must not be started").unwrap();
    fs::write(&ffprobe, "not a program and must not be started").unwrap();
    denied(
        cli(&f, "source.mp4", "new.mp4", &ffmpeg, &ffprobe),
        "source digest differs",
    );
    assert!(!f.path("new.mp4").exists());
    fs::write(f.path("existing.mp4"), b"keep me").unwrap();
    denied(
        cli(&f, "source.mp4", "existing.mp4", &ffmpeg, &ffprobe),
        "destination must be a new",
    );
    assert_eq!(fs::read(f.path("existing.mp4")).unwrap(), b"keep me");
    f.assert_no_stage();
}

fn denied_exact(output: Output, expected: &str) {
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap().trim_end(),
        format!("profit-nova: {expected}")
    );
}

#[test]
fn refuses_urls_before_local_path_resolution() {
    let f = Fixture::new("url");
    f.packet(&packet(&"a".repeat(64)));
    let dummy = f.path("must-not-start");
    for source in [
        "https://example.invalid/private-fixture.mp4",
        "file:///private-fixture.mp4",
    ] {
        denied_exact(
            cli(&f, source, "new.mp4", &dummy, &dummy),
            "media URLs are not accepted; use a local path",
        );
    }
    assert!(!f.path("new.mp4").exists());
    f.assert_no_stage();
}

#[cfg(windows)]
#[test]
fn refuses_actual_ntfs_alternate_data_stream() {
    let f = Fixture::new("ads");
    const ADS: &str = "source.mp4:private-fixture.mp4";
    fs::write(f.path("source.mp4"), b"ordinary file").unwrap();
    fs::write(f.path(ADS), b"separate named stream").expect("Windows fixture needs NTFS");
    assert_eq!(fs::read(f.path(ADS)).unwrap(), b"separate named stream");
    assert_eq!(fs::read(f.path("source.mp4")).unwrap(), b"ordinary file");
    f.packet(&packet(&"a".repeat(64)));
    let dummy = f.path("must-not-start");
    denied_exact(
        cli(&f, ADS, "new.mp4", &dummy, &dummy),
        "alternate data streams are not accepted",
    );
    assert!(!f.path("new.mp4").exists());
    f.assert_no_stage();
}

#[cfg(unix)]
#[test]
fn refuses_linked_directory_as_output_parent() {
    use std::os::unix::fs::symlink;

    let f = Fixture::new("link");
    f.packet(&packet(&"a".repeat(64)));
    fs::write(f.path("source.mp4"), "not a real source").unwrap();
    fs::create_dir(f.path("actual")).unwrap();
    symlink(f.path("actual"), f.path("alias")).unwrap();
    denied(
        cli(
            &f,
            "source.mp4",
            "alias/out.mp4",
            Path::new("x"),
            Path::new("y"),
        ),
        "without traversal or links",
    );
    assert_eq!(fs::read_dir(f.path("actual")).unwrap().count(), 0);
}

fn caption_cli(f: &Fixture, output: &str, approved: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_profit-nova"))
        .current_dir(&f.0)
        .args([
            "export-captions",
            "rights.json",
            "render.json",
            "draft.mp4",
            "transcript.json",
            output,
            "--approved-transcript-sha256",
            approved,
        ])
        .output()
        .unwrap()
}

fn put_transcript(f: &Fixture, data: &Value) -> String {
    let bytes = serde_json::to_vec(&data).unwrap();
    fs::write(f.path("transcript.json"), &bytes).unwrap();
    format!("{:x}", Sha256::digest(bytes))
}

fn exercise_captions(f: &Fixture, render: &Value, source_sha: &str, ffprobe: &Path) {
    let original_receipt = serde_json::to_vec(render).unwrap();
    fs::write(f.path("render.json"), &original_receipt).unwrap();
    let duration = render["captionDurationMs"].as_u64().unwrap();
    let transcript = json!({
        "schemaVersion": 1,
        "clipRevisionSha256": render["clipRevisionSha256"],
        "clipScopeSha256": render["clipScopeSha256"],
        "cues": [
            {"startMs": 1900, "endMs": 2000, "text":"440 Hz before the clip"},
            {"startMs": 2000, "endMs": 2250, "text":"880 Hz before the clip"},
            {"startMs": 2250, "endMs": 2500, "text":"880 Hz & <music> --> 'start'"},
            {"startMs": 2500, "endMs": 3250, "text":"First phrase holds its words Second phrase also holds its words"},
            {"startMs": 3450, "endMs": 2250 + duration + 20, "text":"880 Hz to the end","boundaryTextReviewed":true},
            {"startMs": 3880, "endMs": 3990, "text":"After the clip"}
        ]
    });
    let approved = put_transcript(f, &transcript);
    denied(
        caption_cli(f, "captions.vtt", &"a".repeat(64)),
        "bytes differ from the approved SHA-256",
    );
    let mut p = packet(source_sha);
    p["startMs"] = json!(2251);
    p["endMs"] = json!(3751);
    f.packet(&p);
    denied(
        caption_cli(f, "captions.vtt", &approved),
        "render receipt does not match",
    );
    p = packet(source_sha);
    p["destination"]["accountId"] = json!("private-fixture-alternate");
    p["rights"]["destination"]["accountId"] = p["destination"]["accountId"].clone();
    f.packet(&p);
    denied(
        caption_cli(f, "captions.vtt", &approved),
        "render receipt does not match",
    );
    f.packet(&packet(source_sha));

    let mut p = transcript.clone();
    p["clipRevisionSha256"] = json!("b".repeat(64));
    denied(
        caption_cli(f, "captions.vtt", &put_transcript(f, &p)),
        "not reviewed for this exact clip",
    );
    p = transcript.clone();
    p["cues"][4]["boundaryTextReviewed"] = json!(false);
    denied(
        caption_cli(f, "captions.vtt", &put_transcript(f, &p)),
        "cue 5 crosses a clip boundary",
    );
    p = transcript.clone();
    p["cues"][3]["startMs"] = json!(2499);
    denied(
        caption_cli(f, "captions.vtt", &put_transcript(f, &p)),
        "cue 4 overlaps or precedes cue 3",
    );
    p = transcript.clone();
    p["cues"][2]["text"] = json!("hidden\u{200b}char");
    denied(
        caption_cli(f, "captions.vtt", &put_transcript(f, &p)),
        "hidden/control characters",
    );
    p = transcript.clone();
    p["cues"][2]["text"] = json!("a".repeat(43));
    denied(
        caption_cli(f, "captions.vtt", &put_transcript(f, &p)),
        "will not fit two 42-character lines",
    );
    p = transcript.clone();
    p["cues"] = json!([{"startMs": 1900, "endMs": 2250, "text":"fully outside"}]);
    denied(
        caption_cli(f, "captions.vtt", &put_transcript(f, &p)),
        "no reviewed transcript cues land",
    );
    p = transcript.clone();
    p["cues"] = json!(vec![p["cues"][0].clone(); 2049]);
    denied(
        caption_cli(f, "captions.vtt", &put_transcript(f, &p)),
        "1 to 2048 reviewed cues",
    );
    p = transcript.clone();
    p["cues"][1]["endMs"] = json!(2300);
    p["cues"][1]["boundaryTextReviewed"] = json!(true);
    p["cues"][2]["startMs"] = json!(2300);
    let clipped_head = caption_cli(f, "head.vtt", &put_transcript(f, &p));
    assert!(clipped_head.status.success());
    assert!(
        fs::read_to_string(f.path("head.vtt"))
            .unwrap()
            .contains("00:00:00.000 --> 00:00:00.050")
    );
    assert!(!f.path("captions.vtt").exists());

    let original_video = fs::read(f.path("draft.mp4")).unwrap();
    let mut changed_video = original_video.clone();
    changed_video[0] ^= 1;
    fs::write(f.path("draft.mp4"), changed_video).unwrap();
    put_transcript(f, &transcript);
    denied(
        caption_cli(f, "captions.vtt", &approved),
        "clip bytes differ from the receipt",
    );
    assert!(!f.path("captions.vtt").exists());
    fs::write(f.path("draft.mp4"), &original_video).unwrap();

    let outcome = caption_cli(f, "captions.vtt", &approved);
    assert!(
        outcome.status.success(),
        "{}",
        String::from_utf8_lossy(&outcome.stderr)
    );
    assert!(outcome.stderr.is_empty());
    let vtt = fs::read_to_string(f.path("captions.vtt")).unwrap();
    let expected_tail = format!("00:00:01.{:03}", duration - 1_000);
    assert_eq!(
        vtt,
        format!(
            "WEBVTT\n\nNOTE clip-revision-sha256 {}\nclip-scope-sha256 {}\n\n1\n00:00:00.000 --> 00:00:00.250\n880 Hz &amp; &lt;music&gt; --&gt; 'start'\n\n2\n00:00:00.250 --> 00:00:01.000\nFirst phrase holds its words\nSecond phrase also holds its words\n\n3\n00:00:01.200 --> {expected_tail}\n880 Hz to the end\n\n",
            render["clipRevisionSha256"].as_str().unwrap(),
            render["clipScopeSha256"].as_str().unwrap(),
        )
    );
    let decoded = ffmpeg_output(
        ffprobe,
        f,
        &[
            "-v",
            "error",
            "-show_entries",
            "packet=pts,duration",
            "-of",
            "json",
            "captions.vtt",
        ],
    );
    let parsed: Value = serde_json::from_slice(&decoded).unwrap();
    let timings: Vec<_> = parsed["packets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["pts"].as_u64().unwrap(), p["duration"].as_u64().unwrap()))
        .collect();
    assert_eq!(timings, [(0, 250), (250, 750), (1200, duration - 1200)]);
    let report: Value = serde_json::from_slice(&outcome.stdout).unwrap();
    assert_eq!(
        report,
        json!({
            "schemaVersion": 1,
            "status": "caption-sidecar-local-draft",
            "cueCount": 3,
            "clipRevisionSha256": render["clipRevisionSha256"],
            "clipScopeSha256": render["clipScopeSha256"],
            "transcriptSha256": approved,
            "captionsSha256": format!("{:x}", Sha256::digest(vtt.as_bytes())),
            "providerContacted": false,
            "published": false
        })
    );
    denied(
        caption_cli(f, "captions.vtt", &approved),
        "destination must be a new WebVTT",
    );
    assert_eq!(fs::read_to_string(f.path("captions.vtt")).unwrap(), vtt);
    assert_eq!(fs::read(f.path("render.json")).unwrap(), original_receipt);
    assert_eq!(fs::read(f.path("draft.mp4")).unwrap(), original_video);
    f.assert_no_stage();
    exercise_handoff(f, render, &report);
}

fn handoff_cli(f: &Fixture, output: &str, review: &Value, supplied: Option<&str>) -> Output {
    let bytes = serde_json::to_vec(review).unwrap();
    fs::write(f.path("review.json"), &bytes).unwrap();
    let exact = format!("{:x}", Sha256::digest(bytes));
    Command::new(env!("CARGO_BIN_EXE_profit-nova"))
        .current_dir(&f.0)
        .args([
            "prepare-clip-handoff",
            "rights.json",
            "render.json",
            "draft.mp4",
            "captions.json",
            "captions.vtt",
            "review.json",
            output,
            "--review-sha256",
            supplied.unwrap_or(&exact),
        ])
        .output()
        .unwrap()
}

fn exercise_handoff(f: &Fixture, render: &Value, caption_receipt: &Value) {
    let receipt_bytes = serde_json::to_vec(&caption_receipt).unwrap();
    fs::write(f.path("captions.json"), &receipt_bytes).unwrap();
    let time = now();
    let review = json!({
        "schemaVersion": 1,
        "clipScopeSha256": render["clipScopeSha256"],
        "clipRevisionSha256": render["clipRevisionSha256"],
        "captionsSha256": caption_receipt["captionsSha256"],
        "reviewedAtUnix": time,
        "checks": {
            "rightsStatus": "confirmed-not-revoked",
            "audioRights": "confirmed",
            "captionAccuracy": "confirmed",
            "visiblePrivacy": "confirmed",
            "attribution": {"status":"required", "text":"credit-fixture exact phrase"},
            "sponsorDisclosure": {"status":"not-required"},
            "syntheticDisclosure": {"status":"required", "text":"Synthetic color and audio fixture."}
        }
    });

    let mut incomplete = review.clone();
    incomplete["checks"]["audioRights"] = json!("needs-review");
    incomplete["checks"]["sponsorDisclosure"] = json!({"status": "needs-review"});
    let result = handoff_cli(f, "pending.json", &incomplete, None);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let body: Value = serde_json::from_slice(&fs::read(f.path("pending.json")).unwrap()).unwrap();
    assert_eq!(body["status"], "needs-operator-review");
    assert_eq!(
        body["reviewNeeded"],
        json!(["audio-rights", "sponsor-disclosure"])
    );
    assert!(body["draftApproval"].is_null());

    denied(
        handoff_cli(f, "handoff.json", &review, Some(&"d".repeat(64))),
        "review bytes differ",
    );
    let mut p = review.clone();
    p["checks"]["rightsStatus"] = json!("revoked");
    denied(
        handoff_cli(f, "handoff.json", &p, None),
        "recorded as revoked",
    );
    p = review.clone();
    p["reviewedAtUnix"] = json!(time + 600);
    denied(handoff_cli(f, "handoff.json", &p, None), "future-dated");
    p = review.clone();
    p["checks"]["attribution"]["text"] = json!("bad\u{202e}credit");
    denied(
        handoff_cli(f, "handoff.json", &p, None),
        "requires approved plain-text wording",
    );
    p = review.clone();
    p["checks"]["sponsorDisclosure"] =
        json!({"status":"not-required", "text":"improper extra text"});
    denied(
        handoff_cli(f, "handoff.json", &p, None),
        "invalid handoff review JSON",
    );
    p = review.clone();
    p["captionsSha256"] = json!("f".repeat(64));
    denied(
        handoff_cli(f, "handoff.json", &p, None),
        "operator review does not match",
    );
    let original_vtt = fs::read(f.path("captions.vtt")).unwrap();
    let mut changed = original_vtt.clone();
    changed.extend_from_slice(b"changed");
    fs::write(f.path("captions.vtt"), changed).unwrap();
    denied(
        handoff_cli(f, "handoff.json", &review, None),
        "WebVTT bytes differ",
    );
    fs::write(f.path("captions.vtt"), &original_vtt).unwrap();
    assert!(!f.path("handoff.json").exists());

    let result = handoff_cli(f, "handoff.json", &review, None);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(result.stderr.is_empty());
    let stdout = String::from_utf8(result.stdout).unwrap();
    assert!(!stdout.contains("credit-fixture"));
    assert!(!stdout.contains("private-fixture"));
    let report: Value = serde_json::from_str(&stdout).unwrap();
    let file = fs::read(f.path("handoff.json")).unwrap();
    assert_eq!(
        report,
        json!({
            "schemaVersion":1, "status":"locally-reviewed", "reviewNeeded":[],
            "handoffSha256":format!("{:x}", Sha256::digest(&file)),
            "providerContacted":false, "published":false, "payoutVerified":false
        })
    );
    let local: Value = serde_json::from_slice(&file).unwrap();
    assert_eq!(local["status"], "locally-reviewed");
    assert_eq!(local["checks"], review["checks"]);
    assert_eq!(
        local["draftApproval"],
        json!({
            "campaignId":"private-fixture-campaign", "revisionSha256":render["clipRevisionSha256"],
            "destination":{"platform":"youtube","accountId":"private-fixture-account"},
            "approvedAtUnix":time
        })
    );

    // Feed the exact emitted draftApproval into the earlier CLI; without real publication
    // it must still request publication evidence rather than say it can be submitted.
    let rights: Value = serde_json::from_slice(&fs::read(f.path("rights.json")).unwrap()).unwrap();
    let mut campaign = rights["rights"].clone();
    for field in [
        "localRenderAllowed",
        "reviewedAtUnix",
        "approvedStartMs",
        "approvedEndMs",
    ] {
        campaign.as_object_mut().unwrap().remove(field);
    }
    let campaign_review = json!({
        "schemaVersion":1, "campaignId":rights["campaignId"], "sourceAssetSha256":rights["sourceAssetSha256"],
        "clipRevisionSha256":render["clipRevisionSha256"], "destination":rights["destination"],
        "submissionWindowSeconds":1800, "asOfUnix":time,
        "rights":campaign, "draftApproval":local["draftApproval"],
        "publication":null, "recordedSubmissions":[]
    });
    fs::write(
        f.path("campaign-review.json"),
        serde_json::to_vec(&campaign_review).unwrap(),
    )
    .unwrap();
    let publication = Command::new(env!("CARGO_BIN_EXE_profit-nova"))
        .current_dir(&f.0)
        .args(["review-campaign", "campaign-review.json"])
        .output()
        .unwrap();
    assert!(publication.status.success());
    let status: Value = serde_json::from_slice(&publication.stdout).unwrap();
    assert_eq!(status["decision"], "needs-publication-evidence");
    assert_eq!(status["submissionPerformed"], false);

    denied(
        handoff_cli(f, "handoff.json", &review, None),
        "destination must be a new",
    );
    assert_eq!(fs::read(f.path("handoff.json")).unwrap(), file);
    assert_eq!(fs::read(f.path("captions.vtt")).unwrap(), original_vtt);
    assert_eq!(fs::read(f.path("captions.json")).unwrap(), receipt_bytes);
    f.assert_no_stage();
}

fn ffmpeg_output(exe: &Path, f: &Fixture, args: &[&str]) -> Vec<u8> {
    let result = Command::new(exe)
        .current_dir(&f.0)
        .args(args)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    result.stdout
}

#[test]
fn renders_actual_vertical_clip_with_correct_content_audio_timing_and_privacy() {
    let (ffmpeg, ffprobe) = match (
        env::var_os("PROFIT_NOVA_FFMPEG"),
        env::var_os("PROFIT_NOVA_FFPROBE"),
    ) {
        (Some(m), Some(p)) => (PathBuf::from(m), PathBuf::from(p)),
        (None, None) => {
            eprintln!("render smoke requires PROFIT_NOVA_FFMPEG and PROFIT_NOVA_FFPROBE");
            return;
        }
        _ => panic!("set both tool paths for the real smoke test"),
    };
    let f = Fixture::new("actual media");
    ffmpeg_output(
        &ffmpeg,
        &f,
        &[
            "-hide_banner",
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "color=red:s=320x180:r=24:d=2",
            "-f",
            "lavfi",
            "-i",
            "color=blue:s=320x180:r=24:d=2",
            "-f",
            "lavfi",
            "-i",
            "aevalsrc=0.65*sin(2*PI*if(lt(t\\,2)\\,440\\,880)*t):s=48000:d=4",
            "-filter_complex",
            "[0:v][1:v]concat=n=2:v=1:a=0[v]",
            "-map",
            "[v]",
            "-map",
            "2:a",
            "-metadata",
            &format!("comment={PRIVATE}"),
            "-metadata:s:v:0",
            &format!("handler_name={PRIVATE}"),
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "source with spaces.mp4",
        ],
    );
    let source = fs::read(f.path("source with spaces.mp4")).unwrap();
    assert!(
        source
            .windows(PRIVATE.len())
            .any(|w| w == PRIVATE.as_bytes())
    );
    let source_sha = format!("{:x}", Sha256::digest(&source));
    let mut out_of_source = packet(&source_sha);
    out_of_source["endMs"] = json!(4100);
    out_of_source["rights"]["approvedEndMs"] = json!(4100);
    f.packet(&out_of_source);
    denied(
        cli(&f, "source with spaces.mp4", "draft.mp4", &ffmpeg, &ffprobe),
        "source size, timing",
    );
    assert!(!f.path("draft.mp4").exists());
    f.assert_no_stage();
    f.packet(&packet(&source_sha));
    let run = cli(&f, "source with spaces.mp4", "draft.mp4", &ffmpeg, &ffprobe);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.stderr.is_empty());
    let bytes = fs::read(f.path("draft.mp4")).unwrap();
    let revision = format!("{:x}", Sha256::digest(&bytes));
    let log = String::from_utf8(run.stdout).unwrap();
    assert!(!log.contains("private-fixture"));
    assert!(!log.contains("source with spaces"));
    assert!(
        !bytes
            .windows(PRIVATE.len())
            .any(|w| w == PRIVATE.as_bytes())
    );
    let receipt: Value = serde_json::from_str(&log).unwrap();
    let scope = receipt["clipScopeSha256"].as_str().unwrap();
    assert_eq!(scope.len(), 64);
    assert!(
        scope
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
    let caption_duration = receipt["captionDurationMs"].as_u64().unwrap();
    assert!((1450..=1500).contains(&caption_duration));
    assert_eq!(
        receipt,
        json!({
            "schemaVersion":1, "status":"rendered-local-draft",
            "reviewBasis":"local-attestations-not-provider-verified",
            "width":1080, "height":1920, "durationMs":1500,
            "captionDurationMs":caption_duration, "clipScopeSha256":scope,
            "bytes":bytes.len(), "clipRevisionSha256":revision,
            "providerContacted":false, "published":false, "payoutVerified":false
        })
    );
    for (crop, black) in [("crop=2:2:540:960", false), ("crop=2:2:540:4", true)] {
        let pixel = ffmpeg_output(
            &ffmpeg,
            &f,
            &[
                "-v",
                "error",
                "-i",
                "draft.mp4",
                "-vf",
                crop,
                "-pix_fmt",
                "rgb24",
                "-frames:v",
                "1",
                "-f",
                "rawvideo",
                "pipe:1",
            ],
        );
        assert!(pixel.len() >= 3);
        if black {
            assert!(pixel[0..3].iter().all(|&v| v < 20), "{pixel:?}");
        } else {
            assert!(
                pixel[2] > 170 && pixel[0] < 30 && pixel[1] < 30,
                "{pixel:?}"
            );
        }
    }
    // The selected section is blue with an 880 Hz tone, not the red 440 Hz opening.
    let pcm = ffmpeg_output(
        &ffmpeg,
        &f,
        &[
            "-v",
            "error",
            "-ss",
            "0.15",
            "-i",
            "draft.mp4",
            "-t",
            "0.2",
            "-vn",
            "-ac",
            "1",
            "-ar",
            "8000",
            "-f",
            "s16le",
            "pipe:1",
        ],
    );
    let samples: Vec<_> = pcm
        .chunks_exact(2)
        .map(|x| i16::from_le_bytes([x[0], x[1]]))
        .collect();
    assert_eq!(samples.len(), 1600);
    let crossings = samples
        .windows(2)
        .filter(|pair| pair[0] < 0 && pair[1] >= 0)
        .count();
    assert!((170..=182).contains(&crossings), "{crossings}");
    exercise_captions(&f, &receipt, &source_sha, &ffprobe);
    denied(
        cli(&f, "source with spaces.mp4", "draft.mp4", &ffmpeg, &ffprobe),
        "destination must be a new",
    );
    assert_eq!(fs::read(f.path("draft.mp4")).unwrap(), bytes);
    assert_eq!(fs::read(f.path("source with spaces.mp4")).unwrap(), source);
    // The final commit is create-only even if two renders target the same new name.
    let attempts = std::thread::scope(|scope| {
        let first =
            scope.spawn(|| cli(&f, "source with spaces.mp4", "race.mp4", &ffmpeg, &ffprobe));
        let second =
            scope.spawn(|| cli(&f, "source with spaces.mp4", "race.mp4", &ffmpeg, &ffprobe));
        [first.join().unwrap(), second.join().unwrap()]
    });
    assert_eq!(
        attempts
            .iter()
            .filter(|attempt| attempt.status.success())
            .count(),
        1
    );
    let race = fs::read(f.path("race.mp4")).unwrap();
    let winner = attempts
        .iter()
        .find(|attempt| attempt.status.success())
        .unwrap();
    let race_receipt: Value = serde_json::from_slice(&winner.stdout).unwrap();
    assert_eq!(
        race_receipt["clipRevisionSha256"],
        format!("{:x}", Sha256::digest(&race))
    );
    f.assert_no_stage();
}

fn rank_cli(
    f: &Fixture,
    source: &str,
    output: &str,
    window: &str,
    ffmpeg: &Path,
    ffprobe: &Path,
) -> Output {
    Command::new(env!("CARGO_BIN_EXE_profit-nova"))
        .current_dir(&f.0)
        .args([
            "rank-clip-candidates",
            "rights.json",
            source,
            output,
            "--window-ms",
            window,
            "--ffmpeg",
        ])
        .arg(ffmpeg)
        .arg("--ffprobe")
        .arg(ffprobe)
        .output()
        .unwrap()
}

#[test]
fn ranking_rejects_unreviewed_scope_and_invalid_window_before_media_tools() {
    let f = Fixture::new("rank-preflight");
    let no_tool = f.path("must-not-start");
    let p = packet(&"a".repeat(64));
    f.packet(&p);
    denied(
        rank_cli(&f, "any.mp4", "rank.json", "999", &no_tool, &no_tool),
        "multiple of 250",
    );
    denied(
        rank_cli(&f, "any.mp4", "rank.json", "1750", &no_tool, &no_tool),
        "inside the reviewed interval",
    );
    denied_exact(
        rank_cli(
            &f,
            "https://example.invalid/private-fixture.mp4",
            "rank.json",
            "1000",
            &no_tool,
            &no_tool,
        ),
        "media URLs are not accepted; use a local path",
    );
    let mut p = p;
    p["rights"]["expiresAtUnix"] = json!(now());
    f.packet(&p);
    denied(
        rank_cli(&f, "any.mp4", "rank.json", "1000", &no_tool, &no_tool),
        "expired",
    );
    assert!(!f.path("rank.json").exists());
    f.assert_no_stage();
}

fn plan_batch_cli(
    f: &Fixture,
    output: &str,
    selection: &Value,
    supplied_hash: Option<&str>,
) -> Output {
    let bytes = serde_json::to_vec(selection).unwrap();
    let hash = format!("{:x}", Sha256::digest(&bytes));
    fs::write(f.path("selection.json"), bytes).unwrap();
    Command::new(env!("CARGO_BIN_EXE_profit-nova"))
        .current_dir(&f.0)
        .args([
            "plan-clip-batch",
            "rights.json",
            "private-fixture-source.mp4",
            "highlights.json",
            "selection.json",
            output,
            "--selection-sha256",
            supplied_hash.unwrap_or(&hash),
        ])
        .output()
        .unwrap()
}

fn exercise_batch(f: &Fixture, p: &Value, candidates: &[Value], ffmpeg: &Path, ffprobe: &Path) {
    let mut selections: Vec<_> = candidates
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let start = v["startMs"].as_u64().unwrap();
            json!({"candidateNumber": i + 1, "startMs": start + 125, "endMs": start + 1625})
        })
        .collect();
    selections.sort_unstable_by_key(|e| std::cmp::Reverse(e["startMs"].as_u64().unwrap()));
    let highlights = fs::read(f.path("highlights.json")).unwrap();
    let selection = json!({
        "schemaVersion": 1,
        "candidateReportSha256": format!("{:x}", Sha256::digest(&highlights)),
        "choices": selections,
    });

    denied(
        plan_batch_cli(f, "batch.json", &selection, Some(&"b".repeat(64))),
        "selection bytes differ",
    );
    let mut wrong = selection.clone();
    wrong["choices"][1] = wrong["choices"][0].clone();
    denied(
        plan_batch_cli(f, "batch.json", &wrong, None),
        "select each ranked candidate at most once",
    );
    wrong = selection.clone();
    wrong["choices"][0]["startMs"] = wrong["choices"][1]["startMs"].clone();
    denied(
        plan_batch_cli(f, "batch.json", &wrong, None),
        "edited clip windows overlap",
    );
    wrong = selection.clone();
    wrong["choices"][0]["endMs"] = json!(8001);
    denied(
        plan_batch_cli(f, "batch.json", &wrong, None),
        "inside the scanned interval",
    );
    wrong = selection.clone();
    wrong["choices"][0]["endMs"] = json!(wrong["choices"][0]["startMs"].as_u64().unwrap() + 999);
    denied(
        plan_batch_cli(f, "batch.json", &wrong, None),
        "interval must be 1 to 60 seconds",
    );

    let mut alternate = p.clone();
    alternate["destination"]["accountId"] = json!("private-fixture-different");
    alternate["rights"]["destination"] = alternate["destination"].clone();
    f.packet(&alternate);
    denied(
        plan_batch_cli(f, "batch.json", &selection, None),
        "does not match the reviewed source and scan scope",
    );
    let mut expired = p.clone();
    expired["rights"]["expiresAtUnix"] = json!(now());
    f.packet(&expired);
    denied(plan_batch_cli(f, "batch.json", &selection, None), "expired");
    f.packet(p);
    let mut edited_report = highlights.clone();
    edited_report.push(b' ');
    fs::write(f.path("highlights.json"), edited_report).unwrap();
    denied(
        plan_batch_cli(f, "batch.json", &selection, None),
        "candidate report bytes differ",
    );
    fs::write(f.path("highlights.json"), &highlights).unwrap();
    let clip_bytes = fs::read(f.path("private-fixture-source.mp4")).unwrap();
    let mut wrong_bytes = clip_bytes.clone();
    wrong_bytes[0] ^= 1;
    fs::write(f.path("private-fixture-source.mp4"), wrong_bytes).unwrap();
    denied(
        plan_batch_cli(f, "batch.json", &selection, None),
        "source digest differs",
    );
    fs::write(f.path("private-fixture-source.mp4"), &clip_bytes).unwrap();
    assert!(!f.path("batch.json").exists());

    let plan = plan_batch_cli(f, "batch.json", &selection, None);
    assert!(
        plan.status.success(),
        "{}",
        String::from_utf8_lossy(&plan.stderr)
    );
    assert!(plan.stderr.is_empty());
    let redacted = String::from_utf8(plan.stdout).unwrap();
    assert!(!redacted.contains("private-fixture"));
    let bytes = fs::read(f.path("batch.json")).unwrap();
    let receipt: Value = serde_json::from_str(&redacted).unwrap();
    assert_eq!(
        receipt,
        json!({
            "schemaVersion":1, "status":"local-batch-planned", "jobCount":2,
            "planSha256":format!("{:x}", Sha256::digest(&bytes)),
            "draftApproved":false, "rendered":false, "providerContacted":false, "published":false
        })
    );
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let jobs = body["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 2);
    assert!(
        jobs[0]["renderPacket"]["endMs"].as_u64().unwrap()
            <= jobs[1]["renderPacket"]["startMs"].as_u64().unwrap()
    );
    for job in jobs {
        let id = job["jobId"].as_str().unwrap();
        assert_eq!(id.len(), 64);
        let leaf = job["outputLeaf"].as_str().unwrap();
        assert_eq!(leaf, format!("clip-{id}.mp4"));
        assert!(
            !f.path(leaf).exists(),
            "planning rendered unexpected output"
        );
        assert_eq!(job["renderPacket"]["rights"], p["rights"]);
    }
    assert_ne!(jobs[0]["jobId"], jobs[1]["jobId"]);
    let again = plan_batch_cli(f, "batch.json", &selection, None);
    assert!(again.status.success());
    let replay: Value = serde_json::from_slice(&again.stdout).unwrap();
    assert_eq!(replay["status"], "identical-batch-already-planned");
    assert_eq!(replay["planSha256"], receipt["planSha256"]);
    assert_eq!(fs::read(f.path("batch.json")).unwrap(), bytes);

    let mut reordered = selection.clone();
    reordered["choices"].as_array_mut().unwrap().reverse();
    denied(
        plan_batch_cli(f, "batch.json", &reordered, None),
        "destination must be a new batch JSON",
    );
    assert_eq!(fs::read(f.path("batch.json")).unwrap(), bytes);
    let another = plan_batch_cli(f, "another-batch.json", &reordered, None);
    assert!(another.status.success());
    let other: Value =
        serde_json::from_slice(&fs::read(f.path("another-batch.json")).unwrap()).unwrap();
    assert_eq!(
        body["jobs"], other["jobs"],
        "same independently ordered choices must produce stable job IDs"
    );

    exercise_planned_execution(f, p, jobs, ffmpeg, ffprobe);
}

fn run_planned_clip(f: &Fixture, job: &str, plan: &str, ffmpeg: &Path, ffprobe: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_profit-nova"))
        .current_dir(&f.0)
        .args([
            "run-planned-clip",
            "rights.json",
            "private-fixture-source.mp4",
            "batch.json",
            ".",
            "--job-id",
            job,
            "--plan-sha256",
            plan,
            "--ffmpeg",
        ])
        .arg(ffmpeg)
        .arg("--ffprobe")
        .arg(ffprobe)
        .output()
        .unwrap()
}

fn inspect_cli(f: &Fixture, plan: &str) -> Output {
    inspect_cli_mode(f, plan, &[])
}

fn inspect_cli_mode(f: &Fixture, plan: &str, extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_profit-nova"))
        .current_dir(&f.0)
        .args([
            "inspect-clip-batch",
            "rights.json",
            "private-fixture-source.mp4",
            "batch.json",
            ".",
            "--plan-sha256",
            plan,
        ])
        .args(extra)
        .env("PROFIT_NOVA_FFMPEG", f.path("must-not-start"))
        .env("PROFIT_NOVA_FFPROBE", f.path("must-not-start"))
        .output()
        .unwrap()
}

fn observed_batch(f: &Fixture, plan: &str, states: [&str; 2]) -> Value {
    let out = inspect_cli(f, plan);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stderr.is_empty());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(!text.contains("private-fixture"));
    let body: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(body["status"], "local-batch-status");
    assert_eq!(body["planSha256"], plan);
    assert_eq!(body["published"], false);
    assert_eq!(body["draftApproved"], false);
    assert_eq!(body["providerContacted"], false);
    assert_eq!(body["jobs"].as_array().unwrap().len(), 2);
    for (i, want) in states.iter().enumerate() {
        assert_eq!(body["jobs"][i]["state"], *want);
        assert_eq!(
            body["jobs"][i].get("clipRevisionSha256").is_some(),
            *want == "verified"
        );
    }
    for key in ["missing", "incomplete", "conflicting", "verified"] {
        assert_eq!(
            body["counts"][key],
            states.iter().filter(|&&v| v == key).count()
        );
    }
    let out = inspect_cli_mode(f, plan, &["--html"]);
    assert!(out.status.success() && out.stderr.is_empty());
    let html = String::from_utf8(out.stdout).unwrap();
    assert!(html.starts_with("<!doctype html>"));
    assert!(html.contains("Content-Security-Policy"));
    assert!(html.contains(plan));
    assert!(!html.contains("private-fixture"));
    assert!(!html.contains("<script"));
    assert!(!html.contains("https://"));
    for key in ["missing", "incomplete", "conflicting", "verified"] {
        assert_eq!(
            html.matches(&format!("data-state=\"{key}\"")).count(),
            states.iter().filter(|&&v| v == key).count()
        );
        assert!(html.contains(&format!("href=\"#{key}\"")));
    }
    body
}

fn exercise_planned_execution(
    f: &Fixture,
    authority: &Value,
    jobs: &[Value],
    ffmpeg: &Path,
    ffprobe: &Path,
) {
    let plan_bytes = fs::read(f.path("batch.json")).unwrap();
    let plan = format!("{:x}", Sha256::digest(&plan_bytes));
    let first_id = jobs[0]["jobId"].as_str().unwrap();
    let first_leaf = jobs[0]["outputLeaf"].as_str().unwrap();
    let second_id = jobs[1]["jobId"].as_str().unwrap();
    let second_leaf = jobs[1]["outputLeaf"].as_str().unwrap();
    let first_folder = format!("job-{first_id}");
    let second_folder = format!("job-{second_id}");
    let no_tool = f.path("must-not-start");
    let missing = observed_batch(f, &plan, ["missing", "missing"]);
    assert_eq!(missing["jobs"][0]["jobId"], first_id);
    assert_eq!(missing["jobs"][1]["jobId"], second_id);
    assert!(!f.path(&first_folder).exists());
    assert!(!f.path(&second_folder).exists());
    denied(inspect_cli(f, &"e".repeat(64)), "plan bytes differ");
    denied(
        inspect_cli_mode(f, &"e".repeat(64), &["--html"]),
        "plan bytes differ",
    );
    denied(
        run_planned_clip(f, second_id, &"a".repeat(64), &no_tool, &no_tool),
        "plan bytes differ",
    );
    denied(
        run_planned_clip(f, &"d".repeat(64), &plan, &no_tool, &no_tool),
        "job ID is not in this exact batch",
    );
    let mut changed_rights = authority.clone();
    changed_rights["rights"]["evidenceId"] = json!("private-fixture-new-evidence");
    f.packet(&changed_rights);
    denied(
        run_planned_clip(f, second_id, &plan, &no_tool, &no_tool),
        "does not match the current rights",
    );
    denied(inspect_cli(f, &plan), "does not match the current rights");
    f.packet(authority);
    assert!(!f.path(&second_folder).exists());

    let mut altered: Value = serde_json::from_slice(&plan_bytes).unwrap();
    altered["jobs"][1]["outputLeaf"] = json!("../should-not-be-created.mp4");
    let forged = serde_json::to_vec(&altered).unwrap();
    let forged_sha = format!("{:x}", Sha256::digest(&forged));
    fs::write(f.path("batch.json"), forged).unwrap();
    denied(
        run_planned_clip(f, second_id, &forged_sha, &no_tool, &no_tool),
        "does not match the current rights and reviewed render identity",
    );
    fs::write(f.path("batch.json"), &plan_bytes).unwrap();
    assert!(!f.path(&second_folder).exists());

    fs::create_dir(f.path(&first_folder)).unwrap();
    let incomplete = f.path(&first_folder).join(first_leaf);
    fs::write(&incomplete, b"partial file").unwrap();
    observed_batch(f, &plan, ["incomplete", "missing"]);
    let wrong_type = f.path(&first_folder).join("render-receipt.json");
    fs::create_dir(&wrong_type).unwrap();
    observed_batch(f, &plan, ["conflicting", "missing"]);
    assert!(wrong_type.is_dir());
    assert_eq!(fs::read(&incomplete).unwrap(), b"partial file");
    fs::remove_dir(&wrong_type).unwrap();
    denied(
        run_planned_clip(f, first_id, &plan, &no_tool, &no_tool),
        "in progress or incomplete",
    );
    assert_eq!(fs::read(&incomplete).unwrap(), b"partial file");
    assert!(!f.path(&first_folder).join("render-receipt.json").exists());

    // The first failed render must release its own empty reservation only.
    denied(
        run_planned_clip(f, second_id, &plan, &no_tool, &no_tool),
        "path must exist locally",
    );
    assert!(!f.path(&second_folder).exists());

    let attempts = std::thread::scope(|scope| {
        let a = scope.spawn(|| run_planned_clip(f, second_id, &plan, ffmpeg, ffprobe));
        let b = scope.spawn(|| run_planned_clip(f, second_id, &plan, ffmpeg, ffprobe));
        [a.join().unwrap(), b.join().unwrap()]
    });
    let mut produced = 0;
    for out in attempts {
        if out.status.success() {
            assert!(out.stderr.is_empty());
            let txt = String::from_utf8(out.stdout).unwrap();
            assert!(!txt.contains("private-fixture"));
            let data: Value = serde_json::from_str(&txt).unwrap();
            assert_eq!(data["verifiedComplete"], true);
            assert_eq!(data["draftApproved"], false);
            assert_eq!(data["providerContacted"], false);
            assert_eq!(data["published"], false);
            assert_eq!(data["outputLeaf"], second_leaf);
            assert_eq!(data["outputFolder"], second_folder);
            if data["status"] == "rendered-and-verified-local" {
                produced += 1;
            } else {
                assert_eq!(data["status"], "already-verified-local");
            }
        } else {
            denied(out, "in progress or incomplete");
        }
    }
    assert_eq!(produced, 1);
    let actual_leaf = format!("{second_folder}/{second_leaf}");
    let actual = f.path(&actual_leaf);
    let actual_receipt = f.path(&second_folder).join("render-receipt.json");
    let original_media = fs::read(&actual).unwrap();
    let receipt_bytes = fs::read(&actual_receipt).unwrap();
    let render_receipt: Value = serde_json::from_slice(&receipt_bytes).unwrap();
    assert_eq!(render_receipt["durationMs"], 1500);
    assert_eq!(
        render_receipt["clipRevisionSha256"],
        format!("{:x}", Sha256::digest(&original_media))
    );
    let audio = ffmpeg_output(
        ffmpeg,
        f,
        &[
            "-v",
            "error",
            "-i",
            &actual_leaf,
            "-vn",
            "-ac",
            "1",
            "-ar",
            "8000",
            "-f",
            "s16le",
            "pipe:1",
        ],
    );
    assert!(audio.len() > 8000 && audio.iter().all(|&b| b == 0));

    let checked = observed_batch(f, &plan, ["incomplete", "verified"]);
    assert_eq!(
        checked["jobs"][1]["clipRevisionSha256"],
        render_receipt["clipRevisionSha256"]
    );
    assert_eq!(fs::read(&actual).unwrap(), original_media);
    assert_eq!(fs::read(&actual_receipt).unwrap(), receipt_bytes);

    for leaf in [
        "../review-escape.html",
        "review-x.html:stream",
        "review-X.html",
        "clip.html",
    ] {
        denied(
            inspect_cli_mode(f, &plan, &["--preview-html", leaf]),
            "fresh workspace filename",
        );
    }
    let preview = inspect_cli_mode(f, &plan, &["--preview-html", "review-tested.html"]);
    assert!(
        preview.status.success(),
        "{}",
        String::from_utf8_lossy(&preview.stderr)
    );
    let result: Value = serde_json::from_slice(&preview.stdout).unwrap();
    assert_eq!(result["status"], "local-batch-preview-written");
    assert_eq!(result["playableJobs"], 1);
    assert_eq!(result["published"], false);
    assert_eq!(result["draftApproved"], false);
    let preview_path = f.path("review-tested.html");
    let html = fs::read_to_string(&preview_path).unwrap();
    assert!(html.contains("media-src file:"));
    assert_eq!(html.matches("<video controls preload=\"none\"").count(), 1);
    assert!(html.contains(&format!("src=\"./{actual_leaf}\"")));
    assert!(!html.contains("autoplay") && !html.contains("https://") && !html.contains("<script"));
    assert!(!html.contains("private-fixture-source"));
    denied(
        inspect_cli_mode(f, &plan, &["--preview-html", "review-tested.html"]),
        "destination must be a new",
    );
    assert_eq!(fs::read_to_string(&preview_path).unwrap(), html);

    let existing = run_planned_clip(f, second_id, &plan, &no_tool, &no_tool);
    assert!(
        existing.status.success(),
        "{}",
        String::from_utf8_lossy(&existing.stderr)
    );
    let existing: Value = serde_json::from_slice(&existing.stdout).unwrap();
    assert_eq!(existing["status"], "already-verified-local");
    assert_eq!(
        existing["clipRevisionSha256"],
        render_receipt["clipRevisionSha256"]
    );
    assert_eq!(fs::read(&actual).unwrap(), original_media);
    assert_eq!(fs::read(&actual_receipt).unwrap(), receipt_bytes);

    let mut wrong_media = original_media.clone();
    wrong_media[0] ^= 1;
    fs::write(&actual, &wrong_media).unwrap();
    observed_batch(f, &plan, ["incomplete", "conflicting"]);
    let conflict = inspect_cli_mode(f, &plan, &["--preview-html", "review-conflict.html"]);
    assert!(conflict.status.success());
    let result: Value = serde_json::from_slice(&conflict.stdout).unwrap();
    assert_eq!(result["playableJobs"], 0);
    assert!(
        !fs::read_to_string(f.path("review-conflict.html"))
            .unwrap()
            .contains("<video")
    );
    denied(
        run_planned_clip(f, second_id, &plan, &no_tool, &no_tool),
        "conflict with the exact local render receipt",
    );
    assert_eq!(fs::read(&actual).unwrap(), wrong_media);
    fs::write(&actual, &original_media).unwrap();
    let mut wrong_receipt = render_receipt;
    wrong_receipt["clipScopeSha256"] = json!("a".repeat(64));
    let changed_receipt_bytes = serde_json::to_vec(&wrong_receipt).unwrap();
    fs::write(&actual_receipt, &changed_receipt_bytes).unwrap();
    observed_batch(f, &plan, ["incomplete", "conflicting"]);
    denied(
        run_planned_clip(f, second_id, &plan, &no_tool, &no_tool),
        "conflict with the exact local render receipt",
    );
    assert_eq!(fs::read(&actual_receipt).unwrap(), changed_receipt_bytes);
    fs::write(&actual_receipt, receipt_bytes).unwrap();

    let src = f.path("private-fixture-source.mp4");
    let source = fs::read(&src).unwrap();
    let mut wrong_src = source.clone();
    wrong_src[0] ^= 1;
    fs::write(&src, &wrong_src).unwrap();
    denied(inspect_cli(f, &plan), "source digest differs");
    denied(
        run_planned_clip(f, second_id, &plan, &no_tool, &no_tool),
        "source digest differs",
    );
    fs::write(&src, source).unwrap();
    observed_batch(f, &plan, ["incomplete", "verified"]);
    assert!(fs::read_dir(f.path(&second_folder)).unwrap().count() == 2);
    f.assert_no_stage();
}

#[test]
fn ranks_two_silent_visual_regions_and_renders_a_human_edited_pick() {
    let (ffmpeg, ffprobe) = match (
        env::var_os("PROFIT_NOVA_FFMPEG"),
        env::var_os("PROFIT_NOVA_FFPROBE"),
    ) {
        (Some(m), Some(p)) => (PathBuf::from(m), PathBuf::from(p)),
        (None, None) => {
            eprintln!("visual ranking smoke requires PROFIT_NOVA_FFMPEG and PROFIT_NOVA_FFPROBE");
            return;
        }
        _ => panic!("set both tool paths for the real smoke test"),
    };
    let f = Fixture::new("rank actual");
    ffmpeg_output(
        &ffmpeg,
        &f,
        &[
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=gray:s=320x180:r=24:d=2",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=24:duration=2",
            "-f",
            "lavfi",
            "-i",
            "color=gray:s=320x180:r=24:d=2",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=24:duration=2",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=48000:cl=stereo:d=8",
            "-filter_complex",
            "[0:v][1:v][2:v][3:v]concat=n=4:v=1:a=0[v]",
            "-map",
            "[v]",
            "-map",
            "4:a",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-metadata",
            &format!("comment={PRIVATE}"),
            "private-fixture-source.mp4",
        ],
    );
    let media = fs::read(f.path("private-fixture-source.mp4")).unwrap();
    let preflight = |source: &str| {
        Command::new(env!("CARGO_BIN_EXE_profit-nova"))
            .current_dir(&f.0)
            .args(["inspect-clip-source", source, ".", "--ffprobe"])
            .arg(&ffprobe)
            .output()
            .unwrap()
    };
    let intake = preflight("private-fixture-source.mp4");
    assert!(
        intake.status.success(),
        "{}",
        String::from_utf8_lossy(&intake.stderr)
    );
    assert!(!String::from_utf8_lossy(&intake.stdout).contains("private-fixture"));
    let source_profile: Value = serde_json::from_slice(&intake.stdout).unwrap();
    assert_eq!(source_profile["status"], "compatible-source-profile");
    assert_eq!(
        source_profile["sourceAssetSha256"],
        format!("{:x}", Sha256::digest(&media))
    );
    assert_eq!(source_profile["sourceBytes"], media.len());
    assert_eq!(source_profile["usableDurationMs"], 8000);
    assert_eq!(source_profile["maxReviewIntervalMs"], 60000);
    assert_eq!(source_profile["rightsChecked"], false);
    assert_eq!(source_profile["providerContacted"], false);
    assert_eq!(source_profile["published"], false);
    fs::write(f.path("damaged.mp4"), b"not a valid MP4").unwrap();
    denied(preflight("damaged.mp4"), "media probe failed");
    denied(
        preflight("https://invalid.example/clip.mp4"),
        "media URLs are not accepted",
    );
    assert_eq!(
        fs::read(f.path("private-fixture-source.mp4")).unwrap(),
        media
    );
    f.assert_no_stage();
    let mut p = packet(&format!("{:x}", Sha256::digest(&media)));
    p["startMs"] = json!(250);
    p["endMs"] = json!(8000);
    p["rights"]["approvedStartMs"] = json!(0);
    p["rights"]["approvedEndMs"] = json!(8000);
    f.packet(&p);

    let prepare = rank_cli(
        &f,
        "private-fixture-source.mp4",
        "highlights.json",
        "1750",
        &ffmpeg,
        &ffprobe,
    );
    assert!(
        prepare.status.success(),
        "{}",
        String::from_utf8_lossy(&prepare.stderr)
    );
    assert!(prepare.stderr.is_empty());
    let bytes = fs::read(f.path("highlights.json")).unwrap();
    let report: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(report["algorithm"], "sampled-visual-activity-v1");
    assert_eq!(report["sourceAssetSha256"], p["sourceAssetSha256"]);
    assert_eq!(report["analysisScopeSha256"].as_str().unwrap().len(), 64);
    assert_eq!(report["scannedStartMs"], 250);
    assert_eq!(report["scannedEndMs"], 8000);
    assert_eq!(report["sampledFrameCount"], 31);
    assert_eq!(report["humanReviewRequired"], true);
    assert_eq!(report["providerContacted"], false);
    assert_eq!(report["published"], false);
    assert!(!String::from_utf8_lossy(&bytes).contains("private-fixture"));
    let receipt: Value = serde_json::from_slice(&prepare.stdout).unwrap();
    assert_eq!(
        receipt["reportSha256"],
        format!("{:x}", Sha256::digest(&bytes))
    );
    let highlights = report["candidates"].as_array().unwrap();
    assert_eq!(highlights.len(), 2, "{highlights:?}");
    let mut starts: Vec<_> = highlights
        .iter()
        .map(|v| v["startMs"].as_u64().unwrap())
        .collect();
    starts.sort_unstable();
    assert!((1750..=2500).contains(&starts[0]), "{starts:?}");
    assert!((5750..=6250).contains(&starts[1]), "{starts:?}");
    for window in highlights {
        assert_eq!(
            window["endMs"].as_u64().unwrap() - window["startMs"].as_u64().unwrap(),
            1750
        );
        assert!((1..=1000).contains(&window["activityScorePermille"].as_u64().unwrap()));
    }
    let next = rank_cli(
        &f,
        "private-fixture-source.mp4",
        "repeat.json",
        "1750",
        &ffmpeg,
        &ffprobe,
    );
    assert!(next.status.success());
    assert_eq!(fs::read(f.path("repeat.json")).unwrap(), bytes);

    exercise_batch(&f, &p, highlights, &ffmpeg, &ffprobe);

    // No visual action in the exact opening interval is a real empty result.
    let mut still = p.clone();
    still["startMs"] = json!(0);
    still["endMs"] = json!(1750);
    f.packet(&still);
    let empty = rank_cli(
        &f,
        "private-fixture-source.mp4",
        "empty.json",
        "1750",
        &ffmpeg,
        &ffprobe,
    );
    assert!(
        empty.status.success(),
        "{}",
        String::from_utf8_lossy(&empty.stderr)
    );
    let empty: Value = serde_json::from_slice(&empty.stdout).unwrap();
    assert_eq!(empty["status"], "no-sustained-activity");
    assert_eq!(empty["candidateCount"], 0);

    p["sourceAssetSha256"] = json!("d".repeat(64));
    p["rights"]["sourceAssetSha256"] = p["sourceAssetSha256"].clone();
    f.packet(&p);
    denied(
        rank_cli(
            &f,
            "private-fixture-source.mp4",
            "wrong-source.json",
            "1750",
            &ffmpeg,
            &ffprobe,
        ),
        "source digest differs",
    );
    assert!(!f.path("wrong-source.json").exists());
    denied(
        rank_cli(
            &f,
            "private-fixture-source.mp4",
            "highlights.json",
            "1750",
            &ffmpeg,
            &ffprobe,
        ),
        "destination must be a new candidate JSON",
    );
    assert_eq!(fs::read(f.path("highlights.json")).unwrap(), bytes);
    assert_eq!(
        fs::read(f.path("private-fixture-source.mp4")).unwrap(),
        media
    );
    f.assert_no_stage();
}
