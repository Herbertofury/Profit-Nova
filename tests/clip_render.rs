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
    assert_eq!(
        receipt,
        json!({
            "schemaVersion":1, "status":"rendered-local-draft",
            "reviewBasis":"local-attestations-not-provider-verified",
            "width":1080, "height":1920, "durationMs":1500,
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
