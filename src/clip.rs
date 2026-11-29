//! Offline, file-based full-frame contain adapter. Tools and inputs are explicitly selected.
use crate::{Result, campaign, checked, fail, read_limited, reparse};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAX_PACKET: u64 = 16 * 1024;
const MAX_SOURCE: u64 = 1024 * 1024 * 1024;
const MAX_OUTPUT: u64 = 80 * 1024 * 1024;
const MAX_SOURCE_MS: u64 = 8 * 60 * 60 * 1_000;
const MAX_CLIP_MS: u64 = 60_000;
const MIN_CLIP_MS: u64 = 1_000;
const PROBE_LIMIT: u64 = 8 * 1024;
const PROBE_TIMEOUT: Duration = Duration::from_secs(20);
const RENDER_TIMEOUT: Duration = Duration::from_secs(180);
const WIDTH: u32 = 1080;
const HEIGHT: u32 = 1920;
const SOURCE_PIXELS: u64 = 8_294_400;
static NEXT_STAGE: AtomicU32 = AtomicU32::new(0);

// FFmpeg's MOV demuxer also reads MP4. No URL is ever forwarded from the CLI,
// and external MOV track references are disabled even for local files.
const LOCAL_MP4: &[&str] = &[
    "-max_alloc",
    "268435456",
    "-protocol_whitelist",
    "file",
    "-f",
    "mov",
    "-enable_drefs",
    "0",
    "-use_absolute_path",
    "0",
    "-max_streams",
    "4",
];
const CONTAIN: &str = "scale=1080:1920:force_original_aspect_ratio=decrease:force_divisible_by=2,pad=1080:1920:(ow-iw)/2:(oh-ih)/2:color=black,setsar=1,fps=30";

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Rights {
    evidence_id: String,
    campaign_id: String,
    source_asset_sha256: String,
    destination: campaign::Destination,
    local_render_allowed: bool,
    monetization_allowed: bool,
    valid_from_unix: u64,
    reviewed_at_unix: u64,
    expires_at_unix: u64,
    approved_start_ms: u64,
    approved_end_ms: u64,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Packet {
    schema_version: u8,
    campaign_id: String,
    pub(super) source_asset_sha256: String,
    destination: campaign::Destination,
    pub(super) start_ms: u64,
    pub(super) end_ms: u64,
    rights: Rights,
}

impl Packet {
    pub(super) fn approved_duration(&self, now: u64) -> Result<u64> {
        let duration = self
            .end_ms
            .checked_sub(self.start_ms)
            .filter(|d| (MIN_CLIP_MS..=MAX_CLIP_MS).contains(d) && self.end_ms <= MAX_SOURCE_MS)
            .ok_or("clip interval must be 1 to 60 seconds inside the source limit")?;
        if self.schema_version != 1
            || !campaign::id(&self.campaign_id)
            || !self.destination.valid()
            || !campaign::digest(&self.source_asset_sha256)
            || !campaign::id(&self.rights.evidence_id)
        {
            return fail("invalid render packet schema or identifiers");
        }
        if self.campaign_id != self.rights.campaign_id
            || self.destination != self.rights.destination
            || self.source_asset_sha256 != self.rights.source_asset_sha256
            || !self.rights.local_render_allowed
            || !self.rights.monetization_allowed
            || self.start_ms < self.rights.approved_start_ms
            || self.end_ms > self.rights.approved_end_ms
            || self.rights.approved_end_ms > MAX_SOURCE_MS
        {
            return fail(
                "local rights do not cover this campaign, source, destination, and clip interval",
            );
        }
        let rights = &self.rights;
        if rights.valid_from_unix == 0
            || !(rights.valid_from_unix..=now).contains(&rights.reviewed_at_unix)
            || now >= rights.expires_at_unix
        {
            return fail("rights review is future-dated, not yet valid, or expired");
        }
        Ok(duration)
    }

    pub(super) fn edited(&self, start_ms: u64, end_ms: u64, now: u64) -> Result<Self> {
        let packet = Self {
            start_ms,
            end_ms,
            ..self.clone()
        };
        packet.approved_duration(now)?;
        Ok(packet)
    }

    pub(super) fn render_job_id(&self) -> Result<String> {
        let job = serde_json::to_vec(&(
            "profit-nova-render-job-v1",
            &self.campaign_id,
            &self.source_asset_sha256,
            &self.destination,
            self.start_ms,
            self.end_ms,
            CONTAIN,
        ))?;
        Ok(format!("{:x}", Sha256::digest(job)))
    }

    pub(super) fn draft_approval(
        &self,
        revision_sha256: &str,
        approved_at_unix: u64,
    ) -> serde_json::Value {
        serde_json::json!({
            "campaignId": self.campaign_id,
            "revisionSha256": revision_sha256,
            "destination": self.destination,
            "approvedAtUnix": approved_at_unix,
        })
    }

    pub(super) fn analysis_scope_sha256(&self, window_ms: u64) -> Result<String> {
        let scope = serde_json::to_vec(&(
            "profit-nova-visual-activity-v1",
            &self.campaign_id,
            &self.source_asset_sha256,
            &self.destination,
            self.start_ms,
            self.end_ms,
            window_ms,
        ))?;
        Ok(format!("{:x}", Sha256::digest(scope)))
    }

    fn scope_sha256(&self, revision: &str, caption_duration_ms: u64) -> Result<String> {
        // A domain-tagged, stable serialization of the reviewed render scope.
        // This is a local consistency fingerprint, not a signature.
        let scope = serde_json::to_vec(&(
            "profit-nova-clip-caption-scope-v1",
            &self.campaign_id,
            &self.source_asset_sha256,
            &self.destination,
            self.start_ms,
            self.end_ms,
            revision,
            caption_duration_ms,
        ))?;
        Ok(format!("{:x}", Sha256::digest(scope)))
    }
}

#[derive(Deserialize)]
struct Probe {
    streams: Vec<Stream>,
    format: MediaFormat,
}
#[derive(Deserialize)]
struct Stream {
    codec_name: Option<String>,
    codec_type: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    sample_aspect_ratio: Option<String>,
    avg_frame_rate: Option<String>,
    duration: Option<String>,
    disposition: Option<Disposition>,
}
#[derive(Deserialize)]
struct Disposition {
    attached_pic: u8,
}
#[derive(Deserialize)]
struct MediaFormat {
    duration: String,
    start_time: Option<String>,
}

impl Probe {
    fn av(&self) -> Result<(&Stream, &Stream)> {
        if let [first, second] = self.streams.as_slice() {
            let (v, a) = if first.codec_type.as_deref() == Some("video") {
                (first, second)
            } else {
                (second, first)
            };
            if v.codec_type.as_deref() == Some("video")
                && v.codec_name.as_deref() == Some("h264")
                && v.disposition.as_ref().is_some_and(|d| d.attached_pic == 0)
                && a.codec_type.as_deref() == Some("audio")
                && a.codec_name.as_deref() == Some("aac")
            {
                return Ok((v, a));
            }
        }
        fail("expected exactly one H.264 video and one AAC audio stream")
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Receipt {
    schema_version: u8,
    status: String,
    review_basis: String,
    width: u32,
    height: u32,
    duration_ms: u64,
    pub(super) caption_duration_ms: u64,
    bytes: u64,
    pub(super) clip_revision_sha256: String,
    pub(super) clip_scope_sha256: String,
    provider_contacted: bool,
    published: bool,
    payout_verified: bool,
}

pub(super) fn local_path(path: &Path) -> Result<PathBuf> {
    // Classify URL-shaped input before path components can reinterpret the colon
    // as a Windows alternate data stream. A single-letter drive is not a scheme.
    if path
        .to_str()
        .and_then(|raw| raw.split_once("://"))
        .is_some_and(|(scheme, _)| {
            scheme.len() > 1
                && scheme.as_bytes()[0].is_ascii_alphabetic()
                && scheme
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        })
    {
        return fail("media URLs are not accepted; use a local path");
    }
    #[cfg(windows)]
    if !path.is_absolute() && path.has_root() {
        return fail("only fully qualified drive paths or workspace-relative paths are accepted");
    }
    #[cfg(windows)]
    for part in path.components() {
        use std::path::{Component, Prefix};
        match part {
            Component::Prefix(p)
                if !path.is_absolute()
                    || !matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) =>
            {
                return fail("only local Windows drive paths are accepted");
            }
            Component::Normal(p) if p.to_string_lossy().contains(':') => {
                return fail("alternate data streams are not accepted");
            }
            _ => {}
        }
    }
    checked(path).map_err(|_| "path must exist locally without traversal or links".into())
}

fn mp4_path(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
}

fn verify_tool(path: &Path, name: &str, name_exe: &str) -> Result<PathBuf> {
    let path = local_path(path)?;
    let leaf = path.file_name().and_then(OsStr::to_str);
    if !path.is_file() || !matches!(leaf, Some(n) if n == name || n == name_exe) {
        return fail("select a trusted local FFmpeg or FFprobe executable explicitly");
    }
    Ok(path)
}

struct Stage(PathBuf);
impl Stage {
    fn create(parent: &Path) -> Result<Self> {
        for _ in 0..64 {
            let n = NEXT_STAGE.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".profit-nova-clip-{}-{n}", std::process::id()));
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(_) => return fail("cannot create a private sibling work directory"),
            }
        }
        fail("cannot reserve a new sibling work directory")
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        // Never recursive-clean user paths or follow arbitrary child filenames.
        for name in [
            "source.mp4",
            "clip.mp4",
            "captions.vtt",
            "handoff.json",
            "candidates.json",
            "batch.json",
            "render-receipt.json",
            "review.html",
        ] {
            let _ = fs::remove_file(self.0.join(name));
        }
        let _ = fs::remove_dir(&self.0);
    }
}

fn checked_file(path: &Path, limit: u64) -> Result<File> {
    let m = fs::symlink_metadata(path).map_err(|_| "cannot open selected media file")?;
    if !m.is_file() || reparse(&m) || m.len() == 0 || m.len() > limit {
        return fail("media must be a nonempty regular file within the byte limit");
    }
    let f = File::open(path).map_err(|_| "cannot read selected media file")?;
    if !f.metadata()?.is_file() {
        return fail("media must be a regular file");
    }
    Ok(f)
}

fn digest_copy(input: File, mut output: impl Write, limit: u64) -> Result<(u64, String)> {
    let mut input = input.take(limit + 1);
    let mut hash = Sha256::new();
    let mut total = 0;
    let mut buf = vec![0_u8; 128 * 1024];
    loop {
        let n = input.read(&mut buf).map_err(|_| "media read failed")?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > limit {
            return fail("media exceeds the byte limit");
        }
        hash.update(&buf[..n]);
        output
            .write_all(&buf[..n])
            .map_err(|_| "work file write failed")?;
    }
    if total == 0 {
        return fail("media is empty");
    }
    Ok((total, format!("{:x}", hash.finalize())))
}

fn tool(path: &Path, work: &Path) -> Command {
    let mut cmd = Command::new(path);
    cmd.current_dir(work)
        .env_clear()
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("SystemRoot") {
        cmd.env("SystemRoot", root);
    }
    cmd
}

fn wait(child: &mut Child, timeout: Duration) -> Result<ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(15)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return fail("media tool exceeded its time limit or could not be monitored");
            }
        }
    }
}

fn bounded_stdout(
    mut child: Child,
    limit: u64,
    timeout: Duration,
    failed: &'static str,
) -> Result<Vec<u8>> {
    let stdout = child.stdout.take().expect("piped stdout");
    thread::scope(|scope| -> Result<Vec<u8>> {
        let reader = scope.spawn(move || {
            let mut bytes = Vec::new();
            stdout
                .take(limit + 1)
                .read_to_end(&mut bytes)
                .map(|_| bytes)
        });
        let status = wait(&mut child, timeout)?;
        let bytes = reader.join().map_err(|_| "media output reader failed")??;
        if !status.success() || bytes.len() as u64 > limit {
            return fail(failed);
        }
        Ok(bytes)
    })
}

fn probe(path: &Path, work: &Path, leaf: &str) -> Result<Probe> {
    let child = tool(path, work)
        .args(["-v", "error"])
        .args(LOCAL_MP4)
        .args(["-show_entries", "format=duration,start_time:stream=codec_name,codec_type,width,height,sample_aspect_ratio,avg_frame_rate,duration:stream_disposition=attached_pic", "-of", "json", "-i", leaf])
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "trusted FFprobe could not start")?;
    let bytes = bounded_stdout(
        child,
        PROBE_LIMIT,
        PROBE_TIMEOUT,
        "media probe failed or exceeded its output limit",
    )?;
    serde_json::from_slice(&bytes).map_err(|_| "invalid media probe result".into())
}

pub(super) fn epoch_now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "invalid system clock")?
        .as_secs())
}

fn seconds(value: u64) -> String {
    format!("{}.{:03}", value / 1000, value % 1000)
}

fn millis(value: &str) -> Result<u64> {
    let (whole, frac) = value.split_once('.').unwrap_or((value, ""));
    if whole.is_empty()
        || !whole
            .bytes()
            .chain(frac.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return fail("invalid timestamp in media");
    }
    let mut padded = frac.bytes().map(|b| u64::from(b - b'0')).chain([0; 3]);
    let fraction =
        padded.next().unwrap() * 100 + padded.next().unwrap() * 10 + padded.next().unwrap();
    whole
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_mul(1000))
        .and_then(|n| n.checked_add(fraction))
        .ok_or_else(|| "media timestamp exceeds limits".into())
}

fn source_compatible(media: &Probe, end: u64) -> Result<u64> {
    let (video, audio) = media.av()?;
    let (w, h) = (video.width.unwrap_or(0), video.height.unwrap_or(0));
    let usable_duration_ms = [
        Some(media.format.duration.as_str()),
        video.duration.as_deref(),
        audio.duration.as_deref(),
    ]
    .into_iter()
    .try_fold(MAX_SOURCE_MS, |shortest, value| {
        value
            .and_then(|text| millis(text).ok())
            .filter(|&n| n >= end && n <= MAX_SOURCE_MS)
            .map(|n| shortest.min(n))
    });
    let fps_ok = video
        .avg_frame_rate
        .as_deref()
        .and_then(|s| s.split_once('/'))
        .and_then(|(n, d)| Some((n.parse::<u32>().ok()?, d.parse::<u32>().ok()?)))
        .is_some_and(|(n, d)| n > 0 && d > 0 && u64::from(n) <= u64::from(d) * 120);
    if !(16..=3840).contains(&w)
        || !(16..=3840).contains(&h)
        || u64::from(w) * u64::from(h) > SOURCE_PIXELS
        || !matches!(video.sample_aspect_ratio.as_deref(), Some("1:1") | None)
        || media.format.start_time.as_deref().map(millis).transpose()? != Some(0)
        || usable_duration_ms.is_none()
        || !fps_ok
    {
        return fail(
            "source size, timing, frame rate, or pixel shape is outside the supported MP4 profile",
        );
    }
    usable_duration_ms.ok_or_else(|| "source timing is outside the supported MP4 profile".into())
}

pub(super) fn inspect_source_profile(
    source: &Path,
    workspace: &Path,
    ffprobe: &Path,
) -> Result<serde_json::Value> {
    if !mp4_path(source) {
        return fail("source preflight requires one local .mp4 file");
    }
    let source = checked_file(&local_path(source)?, MAX_SOURCE)?;
    let parent = local_path(workspace)?;
    if !parent.is_dir() {
        return fail("select an existing private local workspace");
    }
    let ffprobe = verify_tool(ffprobe, "ffprobe", "ffprobe.exe")?;
    let stage = Stage::create(&parent)?;
    let (bytes, sha256) = stage_source_bytes(source, &stage)?;
    let media = probe(&ffprobe, &stage.0, "source.mp4")?;
    let usable_duration_ms = source_compatible(&media, MIN_CLIP_MS)?;
    let (video, _) = media.av()?;
    Ok(serde_json::json!({
        "schemaVersion": 1,
        "status": "compatible-source-profile",
        "sourceAssetSha256": sha256,
        "sourceBytes": bytes,
        "usableDurationMs": usable_duration_ms,
        "width": video.width,
        "height": video.height,
        "maxReviewIntervalMs": MAX_CLIP_MS,
        "rightsChecked": false,
        "providerContacted": false,
        "published": false
    }))
}

pub(super) const THUMB_PIXELS: usize = 64 * 36;
pub(super) const THUMB_INTERVAL_MS: u64 = 250;

pub(super) fn verify_source_bytes(packet: &Packet, source: &Path) -> Result<()> {
    if !mp4_path(source) {
        return fail("batch planning requires the exact reviewed local MP4 source");
    }
    let source = checked_file(&local_path(source)?, MAX_SOURCE)?;
    let (_, hash) = digest_copy(source, io::sink(), MAX_SOURCE)?;
    if hash != packet.source_asset_sha256 {
        return fail("source digest differs from the reviewed asset");
    }
    Ok(())
}

fn stage_source_bytes(source: File, stage: &Stage) -> Result<(u64, String)> {
    let output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(stage.0.join("source.mp4"))?;
    digest_copy(source, output, MAX_SOURCE)
}

fn stage_reviewed_source(
    packet: &Packet,
    source: File,
    stage: &Stage,
    ffprobe: &Path,
) -> Result<()> {
    let (_, hash) = stage_source_bytes(source, stage)?;
    if hash != packet.source_asset_sha256 {
        return fail("source digest differs from the reviewed asset");
    }
    source_compatible(&probe(ffprobe, &stage.0, "source.mp4")?, packet.end_ms).map(|_| ())
}

pub(super) fn sample_reviewed_video(
    packet: &Packet,
    source: &Path,
    planned_output: &Path,
    ffmpeg: &Path,
    ffprobe: &Path,
    duration: u64,
) -> Result<Vec<u8>> {
    if !mp4_path(source) {
        return fail("candidate analysis requires a local .mp4 source");
    }
    let (parent, _) = fresh_path(planned_output, "json", "candidate JSON")?;
    let source = checked_file(&local_path(source)?, MAX_SOURCE)?;
    let ffmpeg = verify_tool(ffmpeg, "ffmpeg", "ffmpeg.exe")?;
    let ffprobe = verify_tool(ffprobe, "ffprobe", "ffprobe.exe")?;
    let stage = Stage::create(&parent)?;
    stage_reviewed_source(packet, source, &stage, &ffprobe)?;
    let frames = duration / THUMB_INTERVAL_MS;
    let child = tool(&ffmpeg, &stage.0)
        .args(["-hide_banner", "-nostdin", "-loglevel", "error", "-xerror", "-filter_threads", "1"])
        .args(LOCAL_MP4)
        .args([
            "-ss", &seconds(packet.start_ms), "-threads", "2", "-max_pixels", "8294400",
            "-i", "source.mp4", "-t", &seconds(duration), "-map", "0:v:0", "-an",
            "-vf", "fps=4:start_time=0,scale=64:36:force_original_aspect_ratio=decrease:force_divisible_by=2,pad=64:36:(ow-iw)/2:(oh-ih)/2,setsar=1,format=gray",
            "-frames:v", &frames.to_string(), "-c:v", "rawvideo", "-threads", "1", "-f", "rawvideo", "pipe:1",
        ])
        .stdout(Stdio::piped()).spawn().map_err(|_| "trusted FFmpeg could not start visual analysis")?;
    let bytes = bounded_stdout(
        child,
        frames * THUMB_PIXELS as u64,
        Duration::from_secs(65),
        "local visual analysis failed or exceeded its thumbnail limit",
    )?;
    if bytes.len() != frames as usize * THUMB_PIXELS {
        return fail(
            "source did not yield the exact thumbnail timeline; use a shorter verified interval",
        );
    }
    Ok(bytes)
}

fn render(path: &Path, work: &Path, start: u64, duration: u64) -> Result<()> {
    let mut child = tool(path, work)
        .args([
            "-hide_banner",
            "-nostdin",
            "-loglevel",
            "error",
            "-xerror",
            "-n",
            "-filter_threads",
            "2",
        ])
        .args(LOCAL_MP4)
        .args([
            "-ss",
            &seconds(start),
            "-threads",
            "2",
            "-max_pixels",
            "8294400",
            "-i",
            "source.mp4",
            "-t",
            &seconds(duration),
            "-map",
            "0:v:0",
            "-map",
            "0:a:0",
            "-map_metadata",
            "-1",
            "-map_metadata:s",
            "-1",
            "-map_chapters",
            "-1",
            "-vf",
            CONTAIN,
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "21",
            "-maxrate",
            "8M",
            "-bufsize",
            "16M",
            "-pix_fmt",
            "yuv420p",
            "-threads",
            "2",
            "-c:a",
            "aac",
            "-b:a",
            "128k",
            "-ac",
            "2",
            "-ar",
            "48000",
            "-movflags",
            "+faststart",
            "-fs",
            &MAX_OUTPUT.to_string(),
            "-f",
            "mp4",
            "clip.mp4",
        ])
        .stdout(Stdio::null())
        .spawn()
        .map_err(|_| "trusted FFmpeg could not start")?;
    if !wait(&mut child, RENDER_TIMEOUT)?.success() {
        return fail("FFmpeg failed to render the supported local MP4");
    }
    Ok(())
}

pub(super) fn load_packet(path: &Path) -> Result<Packet> {
    let packet_data = read_limited(&local_path(path)?, MAX_PACKET)
        .map_err(|_| "render packet must be a bounded local regular file")?;
    serde_json::from_slice(&packet_data).map_err(|_| "invalid render packet JSON or schema".into())
}

pub(super) fn verify_render(
    packet: &Packet,
    receipt_path: &Path,
    media: &Path,
    approved_duration_ms: u64,
) -> Result<Receipt> {
    let data = read_limited(&local_path(receipt_path)?, MAX_PACKET)
        .map_err(|_| "render receipt must be a bounded local regular file")?;
    let receipt: Receipt = serde_json::from_slice(&data)
        .map_err(|_| "render receipt lacks caption binding; use a new render receipt")?;
    if receipt.schema_version != 1
        || receipt.status != "rendered-local-draft"
        || receipt.review_basis != "local-attestations-not-provider-verified"
        || receipt.provider_contacted
        || receipt.published
        || receipt.payout_verified
        || (receipt.width, receipt.height) != (WIDTH, HEIGHT)
        || !campaign::digest(&receipt.clip_revision_sha256)
        || receipt.duration_ms.abs_diff(approved_duration_ms) > 50
        || !(1..=receipt.duration_ms.min(approved_duration_ms))
            .contains(&receipt.caption_duration_ms)
        || receipt.caption_duration_ms.abs_diff(approved_duration_ms) > 50
        || receipt.clip_scope_sha256
            != packet.scope_sha256(&receipt.clip_revision_sha256, receipt.caption_duration_ms)?
    {
        return fail(
            "render receipt does not match the reviewed campaign, source, destination and interval",
        );
    }
    if !mp4_path(media) {
        return fail("captioning requires the exact rendered local MP4");
    }
    let (size, revision) = digest_copy(
        checked_file(&local_path(media)?, MAX_OUTPUT)?,
        io::sink(),
        MAX_OUTPUT,
    )?;
    if size != receipt.bytes || revision != receipt.clip_revision_sha256 {
        return fail("rendered clip bytes differ from the receipt");
    }
    Ok(receipt)
}

fn fresh_path(output: &Path, extension: &str, label: &str) -> Result<(PathBuf, PathBuf)> {
    if !output
        .extension()
        .and_then(OsStr::to_str)
        .is_some_and(|e| e.eq_ignore_ascii_case(extension))
    {
        return fail(&format!("output needs a fresh {label} filename"));
    }
    let name = output.file_name().ok_or("output needs a fresh filename")?;
    if name.to_string_lossy().contains(':') {
        return fail("invalid output filename");
    }
    let parent = local_path(
        output
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new(".")),
    )?;
    let output = parent.join(name);
    if !parent.is_dir()
        || !matches!(fs::symlink_metadata(&output), Err(ref e) if e.kind() == io::ErrorKind::NotFound)
    {
        return fail(&format!(
            "destination must be a new {label} in an existing local directory"
        ));
    }
    Ok((parent, output))
}

fn promote(stage_file: &Path, output: &Path, label: &str) -> Result<()> {
    // Same-parent hard link is an atomic create-only commit. Never use a clobbering rename.
    fs::hard_link(stage_file, output).map_err(|_| {
        format!("could not publish a new {label} atomically; destination exists or its filesystem does not support local hard links").into()
    })
}

pub(super) enum Export {
    Captions,
    Handoff,
    Candidates,
    Batch,
    RenderReceipt,
    ReviewPreview,
}
pub(super) fn write_export(
    packet: &Packet,
    kind: Export,
    output: &Path,
    body: &[u8],
) -> Result<()> {
    let (extension, label, leaf) = match kind {
        Export::Captions => ("vtt", "WebVTT", "captions.vtt"),
        Export::Handoff => ("json", "handoff JSON", "handoff.json"),
        Export::Candidates => ("json", "candidate JSON", "candidates.json"),
        Export::Batch => ("json", "batch JSON", "batch.json"),
        Export::RenderReceipt => ("json", "render receipt JSON", "render-receipt.json"),
        Export::ReviewPreview => ("html", "local preview HTML", "review.html"),
    };
    let (parent, output) = fresh_path(output, extension, label)?;
    let stage = Stage::create(&parent)?;
    let staged = stage.0.join(leaf);
    crate::write_new(&staged, body)?;
    packet.approved_duration(epoch_now()?)?;
    promote(&staged, &output, label)
}

pub fn run(
    packet_file: &Path,
    source: &Path,
    output: &Path,
    ffmpeg: &Path,
    ffprobe: &Path,
) -> Result<Receipt> {
    run_packet(&load_packet(packet_file)?, source, output, ffmpeg, ffprobe)
}

pub(super) fn run_packet(
    packet: &Packet,
    source: &Path,
    output: &Path,
    ffmpeg: &Path,
    ffprobe: &Path,
) -> Result<Receipt> {
    let duration = packet.approved_duration(epoch_now()?)?;

    if !mp4_path(source) || !mp4_path(output) {
        return fail("source and destination must be local .mp4 files");
    }
    let source = local_path(source)?;
    let (parent, output) = fresh_path(output, "mp4", "MP4")?;
    let source = checked_file(&source, MAX_SOURCE)?;
    let ffmpeg = verify_tool(ffmpeg, "ffmpeg", "ffmpeg.exe")?;
    let ffprobe = verify_tool(ffprobe, "ffprobe", "ffprobe.exe")?;
    let stage = Stage::create(&parent)?;
    stage_reviewed_source(packet, source, &stage, &ffprobe)?;
    render(&ffmpeg, &stage.0, packet.start_ms, duration)?;
    let rendered = stage.0.join("clip.mp4");
    let clip = checked_file(&rendered, MAX_OUTPUT)?;
    let media = probe(&ffprobe, &stage.0, "clip.mp4")?;
    let (v, a) = media.av()?;
    let actual = millis(&media.format.duration)?;
    let verified_lengths = [
        Some(actual),
        v.duration.as_deref().map(millis).transpose()?,
        a.duration.as_deref().map(millis).transpose()?,
    ];
    if v.width != Some(WIDTH)
        || v.height != Some(HEIGHT)
        || v.sample_aspect_ratio.as_deref() != Some("1:1")
        || v.avg_frame_rate.as_deref() != Some("30/1")
        || media.format.start_time.as_deref().map(millis).transpose()? != Some(0)
        || verified_lengths
            .into_iter()
            .any(|t| t.is_none_or(|ms| ms.abs_diff(duration) > 50))
    {
        return fail("rendered media failed geometry, frame rate, or duration verification");
    }
    let caption_duration_ms = verified_lengths
        .into_iter()
        .flatten()
        .fold(duration, u64::min);
    let (bytes, clip_revision_sha256) = digest_copy(clip, io::sink(), MAX_OUTPUT)?;
    let clip_scope_sha256 = packet.scope_sha256(&clip_revision_sha256, caption_duration_ms)?;
    OpenOptions::new().write(true).open(&rendered)?.sync_all()?;
    packet.approved_duration(epoch_now()?)?;
    promote(&rendered, &output, "MP4")?;
    Ok(Receipt {
        schema_version: 1,
        status: "rendered-local-draft".into(),
        review_basis: "local-attestations-not-provider-verified".into(),
        width: WIDTH,
        height: HEIGHT,
        duration_ms: actual,
        caption_duration_ms,
        bytes,
        clip_revision_sha256,
        clip_scope_sha256,
        provider_contacted: false,
        published: false,
        payout_verified: false,
    })
}
