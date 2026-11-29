//! Explicitly render one selected local job; never adopt an unverified artifact.
use crate::{Result, batch, clip, fail, format_json};
use serde::Serialize;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

const RECEIPT_LEAF: &str = "render-receipt.json";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    schema_version: u8,
    status: &'static str,
    job_id: String,
    output_folder: String,
    output_leaf: String,
    receipt_leaf: &'static str,
    clip_revision_sha256: String,
    verified_complete: bool,
    draft_approved: bool,
    provider_contacted: bool,
    published: bool,
}

struct JobPaths {
    folder_name: String,
    folder: PathBuf,
    media: PathBuf,
    receipt: PathBuf,
}

impl JobPaths {
    fn new(workspace: &Path, job: &batch::Job) -> Self {
        let folder_name = format!("job-{}", job.job_id);
        let folder = workspace.join(&folder_name);
        let media = folder.join(&job.output_leaf);
        let receipt = folder.join(RECEIPT_LEAF);
        Self {
            folder_name,
            folder,
            media,
            receipt,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PathKind {
    Missing,
    Directory,
    File,
    Conflict,
}

fn path_kind(path: &Path) -> PathKind {
    match fs::symlink_metadata(path) {
        Ok(meta) if crate::reparse(&meta) => PathKind::Conflict,
        Ok(meta) if meta.is_dir() => PathKind::Directory,
        Ok(meta) if meta.is_file() => PathKind::File,
        Err(e) if e.kind() == io::ErrorKind::NotFound => PathKind::Missing,
        _ => PathKind::Conflict,
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct JobStatus {
    job_id: String,
    state: &'static str,
    output_folder: String,
    output_leaf: String,
    receipt_leaf: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    clip_revision_sha256: Option<String>,
}

#[derive(Default, Serialize)]
struct Counts {
    missing: usize,
    incomplete: usize,
    conflicting: usize,
    verified: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchStatus<'a> {
    schema_version: u8,
    status: &'static str,
    plan_sha256: &'a str,
    counts: Counts,
    jobs: Vec<JobStatus>,
    draft_approved: bool,
    provider_contacted: bool,
    published: bool,
}

pub fn inspect<'a>(paths: [&Path; 4], plan_sha256: &'a str) -> Result<BatchStatus<'a>> {
    let [rights, source, plan, workspace] = paths;
    let authority = clip::load_packet(rights)?;
    let workspace = checked_workspace(workspace)?;
    inspect_checked(&authority, source, plan, &workspace, plan_sha256)
}

fn inspect_checked<'a>(
    authority: &clip::Packet,
    source: &Path,
    plan: &Path,
    workspace: &Path,
    plan_sha256: &'a str,
) -> Result<BatchStatus<'a>> {
    let now = clip::epoch_now()?;
    authority.approved_duration(now)?;
    let jobs = batch::load_plan_jobs(authority, plan, plan_sha256, now)?;
    clip::verify_source_bytes(authority, source)?;

    let mut counts = Counts::default();
    let mut report = Vec::with_capacity(jobs.len());
    for job in jobs {
        let paths = JobPaths::new(workspace, &job);
        let packet = &job.render_packet;
        let duration = packet.approved_duration(now)?;
        let mut digest = None;
        let state = match path_kind(&paths.folder) {
            PathKind::Missing => {
                counts.missing += 1;
                "missing"
            }
            PathKind::Directory if clip::local_path(&paths.folder).is_ok() => {
                match (path_kind(&paths.media), path_kind(&paths.receipt)) {
                    (PathKind::Missing, PathKind::Missing | PathKind::File)
                    | (PathKind::File, PathKind::Missing) => {
                        counts.incomplete += 1;
                        "incomplete"
                    }
                    (PathKind::File, PathKind::File) => {
                        match clip::verify_render(packet, &paths.receipt, &paths.media, duration) {
                            Ok(receipt) => {
                                digest = Some(receipt.clip_revision_sha256);
                                counts.verified += 1;
                                "verified"
                            }
                            Err(_) => {
                                counts.conflicting += 1;
                                "conflicting"
                            }
                        }
                    }
                    _ => {
                        counts.conflicting += 1;
                        "conflicting"
                    }
                }
            }
            _ => {
                counts.conflicting += 1;
                "conflicting"
            }
        };
        report.push(JobStatus {
            job_id: job.job_id,
            state,
            output_folder: paths.folder_name,
            output_leaf: job.output_leaf,
            receipt_leaf: RECEIPT_LEAF,
            clip_revision_sha256: digest,
        });
    }
    authority.approved_duration(clip::epoch_now()?)?;
    Ok(BatchStatus {
        schema_version: 1,
        status: "local-batch-status",
        plan_sha256,
        counts,
        jobs: report,
        draft_approved: false,
        provider_contacted: false,
        published: false,
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview<'a> {
    schema_version: u8,
    status: &'static str,
    output_leaf: &'a str,
    playable_jobs: usize,
    draft_approved: bool,
    provider_contacted: bool,
    published: bool,
}

pub fn write_preview<'a>(
    paths: [&Path; 4],
    plan_sha256: &str,
    leaf: &'a str,
) -> Result<Preview<'a>> {
    let id = leaf
        .strip_prefix("review-")
        .and_then(|v| v.strip_suffix(".html"));
    if !id.is_some_and(|v| {
        (1..=48).contains(&v.len())
            && v.bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
    }) {
        return fail("preview must be a fresh workspace filename like review-first.html");
    }
    let [rights, source, plan, workspace] = paths;
    let workspace = checked_workspace(workspace)?;
    let authority = clip::load_packet(rights)?;
    let status = inspect_checked(&authority, source, plan, &workspace, plan_sha256)?;
    let html = status.html(true)?;
    clip::write_export(
        &authority,
        clip::Export::ReviewPreview,
        &workspace.join(leaf),
        html.as_bytes(),
    )?;
    Ok(Preview {
        schema_version: 1,
        status: "local-batch-preview-written",
        output_leaf: leaf,
        playable_jobs: status.counts.verified,
        draft_approved: false,
        provider_contacted: false,
        published: false,
    })
}

fn checked_workspace(path: &Path) -> Result<PathBuf> {
    let workspace = clip::local_path(path)?;
    if !workspace.is_dir() {
        return fail("planned jobs require an existing local workspace directory");
    }
    Ok(workspace)
}

fn exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(_) => fail("cannot inspect planned job artifacts"),
    }
}

pub fn run(paths: [&Path; 6], job_id: &str, plan_sha256: &str) -> Result<Receipt> {
    let [rights, source, plan, workspace, ffmpeg, ffprobe] = paths;
    let authority = clip::load_packet(rights)?;
    let now = clip::epoch_now()?;
    authority.approved_duration(now)?;
    let job = batch::load_selected_job(&authority, plan, plan_sha256, job_id, now)?;
    let packet = &job.render_packet;
    let duration = packet.approved_duration(now)?;
    let workspace = checked_workspace(workspace)?;
    let JobPaths {
        folder_name: output_folder,
        folder,
        media,
        receipt,
    } = JobPaths::new(&workspace, &job);
    // Atomic directory reservation prevents two invocations from both rendering
    // the same job. Only the caller that made the folder may write new artifacts.
    let create = {
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(&folder)
        }
        #[cfg(not(unix))]
        {
            fs::create_dir(&folder)
        }
    };
    let (status, verified) = match create {
        Ok(()) => {
            let first = (|| -> Result<clip::Receipt> {
                let rendered = clip::run_packet(packet, source, &media, ffmpeg, ffprobe)?;
                // Install the validated receipt last. A crash between artifacts
                // must not be counted as completion or silently rerendered.
                clip::write_export(
                    packet,
                    clip::Export::RenderReceipt,
                    &receipt,
                    &format_json(&rendered)?,
                )?;
                clip::verify_render(packet, &receipt, &media, duration)
            })();
            if first.is_err() {
                let _ = fs::remove_dir(&folder); // Only an empty directory this invocation created.
            }
            ("rendered-and-verified-local", first?)
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            if !clip::local_path(&folder)?.is_dir() {
                return fail("planned job folder conflicts with an existing path");
            }
            if !exists(&media)? || !exists(&receipt)? {
                return fail(
                    "planned job is in progress or incomplete; inspect its folder before moving it aside",
                );
            }
            clip::verify_source_bytes(packet, source)?;
            let verified = clip::verify_render(packet, &receipt, &media, duration)
                .map_err(|_| "planned job artifacts conflict with the exact local render receipt; nothing was changed")?;
            ("already-verified-local", verified)
        }
        Err(_) => return fail("could not reserve the planned job directory"),
    };
    packet.approved_duration(clip::epoch_now()?)?;
    Ok(Receipt {
        schema_version: 1,
        status,
        job_id: job.job_id,
        output_folder,
        output_leaf: job.output_leaf,
        receipt_leaf: RECEIPT_LEAF,
        clip_revision_sha256: verified.clip_revision_sha256,
        verified_complete: true,
        draft_approved: false,
        provider_contacted: false,
        published: false,
    })
}

impl BatchStatus<'_> {
    /// Offline presentation of the same checked state; never opens media or paths.
    pub fn review_html(&self) -> Result<String> {
        self.html(false)
    }

    fn html(&self, preview: bool) -> Result<String> {
        use crate::escape;
        use std::fmt::Write;
        let groups = [
            (
                "verified",
                "Verified",
                self.counts.verified,
                "These local outputs and receipts match the plan. Verify the creative edit and captions separately.",
            ),
            (
                "conflicting",
                "Conflicting",
                self.counts.conflicting,
                "Inspect the existing files separately. Keep them unchanged while you compare the receipt and plan.",
            ),
            (
                "incomplete",
                "Incomplete",
                self.counts.incomplete,
                "Check whether a local render is still running before taking any action.",
            ),
            (
                "missing",
                "Missing",
                self.counts.missing,
                "No output is recorded. Explicitly choose a planned job when you are ready to render.",
            ),
        ];
        let mut out = String::from(
            r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'"#,
        );
        if preview {
            out.push_str("; media-src file:");
        }
        out.push_str(
            r#"">
<title>Clip batch review · Profit Nova</title>
<style>
:root{color-scheme:dark;font-family:system-ui,sans-serif;background:#08090b;color:#f1f4fb}
*{box-sizing:border-box}body{margin:0 auto;padding:clamp(16px,4vw,42px);max-width:62rem;line-height:1.5}
h1,h2,p,dl{margin:0}h1{font-size:clamp(1.9rem,5vw,3rem);letter-spacing:-.04em}h2{font-size:1.15rem}
header p,section p,footer,dt{color:#b0bbcd}.eyebrow{font-size:.78rem;font-weight:700;text-transform:uppercase;letter-spacing:.13em;color:#94d9d4}
nav{display:grid;grid-template-columns:repeat(auto-fit,minmax(7.5rem,1fr));gap:.55rem;margin:1.2rem 0}
nav a{background:#131923;border:1px solid #37455a;border-radius:.65rem;padding:.65rem .8rem;color:inherit;text-decoration:none}
nav a:hover{border-color:#a2ddd9}nav strong{display:block;font-size:1.35rem}
a:focus-visible,summary:focus-visible{outline:3px solid #9fe3dc;outline-offset:3px}
section{margin:0 0 .75rem;padding:.8rem 1rem;border:1px solid #2b3747;border-radius:.65rem;background:#10151d;scroll-margin-top:12px}
section:target{border-color:#a2ddd9}summary{cursor:pointer;font-weight:700;color:#ecf3fb}
ul{padding:0;list-style:none;margin:.55rem 0 0}li+li{border-top:1px solid #2b3747;margin-top:.5rem;padding-top:.5rem}
dl{display:grid;grid-template-columns:clamp(5rem,20vw,8.6rem) minmax(0,1fr);column-gap:.55rem;font-size:.86rem}
dd{margin:0}code{overflow-wrap:anywhere}li details{padding:.33rem 0}li summary span{color:#b0bbcd;font-size:.8rem;margin-inline-start:.4rem}li dl{margin-top:.35rem}footer{margin:.9rem 0;font-size:.82rem}
video{display:block;width:min(100%,19rem);max-height:26rem;margin:.5rem 0;background:#000;border-radius:.45rem}
@media print{video{display:none}:root,section,nav a{color:#000;background:#fff}header p,section p,footer,dt,.eyebrow,summary{color:#222}}
</style></head><body>
<header><p class="eyebrow">Profit Nova · Creator Studio</p><h1>Clip batch review</h1>
<p>Local inspection only. A verified render is still a draft and has not been approved or published.</p>"#,
        );
        if preview {
            out.push_str("<p>Open from the original private workspace. Playback reads local files, not copies; make a new review if any file changes.</p>");
        }
        out.push_str(
            r#"</header>
<nav aria-label="Jump to clip status">
"#,
        );
        for (state, title, count, _) in groups {
            writeln!(
                out,
                "<a href=\"#{state}\"><strong>{count}</strong>{title}</a>"
            )?;
        }
        out.push_str("</nav><main>\n");
        for (state, title, count, note) in groups {
            let display = if count > 0 { " open" } else { "" };
            writeln!(
                out,
                "<section id=\"{state}\"><h2>{title} · {count}</h2><p>{note}</p><details{display}><summary>Show {title} jobs</summary>"
            )?;
            if count == 0 {
                out.push_str("<p>No jobs in this group.</p>");
            } else {
                out.push_str("<ul>\n");
                for (index, j) in self
                    .jobs
                    .iter()
                    .enumerate()
                    .filter(|(_, job)| job.state == state)
                {
                    let short_id = j.job_id.get(..12).unwrap_or(&j.job_id);
                    write!(
                        out,
                        "<li data-state=\"{state}\"><details><summary>Clip {} <span>{}</span></summary><dl><dt>File</dt><dd><code>{}</code></dd><dt>Job</dt><dd><code>{}</code></dd><dt>Local folder</dt><dd><code>{}</code></dd><dt>Receipt</dt><dd><code>{}</code></dd>",
                        index + 1,
                        escape(short_id),
                        escape(&j.output_leaf),
                        escape(&j.job_id),
                        escape(&j.output_folder),
                        escape(j.receipt_leaf)
                    )?;
                    if let Some(digest) = &j.clip_revision_sha256 {
                        write!(
                            out,
                            "<dt>Clip SHA-256</dt><dd><code>{}</code></dd>",
                            escape(digest)
                        )?;
                    }
                    out.push_str("</dl>");
                    if preview && state == "verified" {
                        // Construct the only permitted URL from a known job digest,
                        // never from a path read out of a user-editable document.
                        if !crate::campaign::digest(&j.job_id) {
                            return fail("invalid verified job identity");
                        }
                        let id = &j.job_id;
                        writeln!(
                            out,
                            "<details><summary>Preview clip {}</summary><video controls preload=\"none\" aria-label=\"Clip {} playback\"><source src=\"./job-{id}/clip-{id}.mp4\" type=\"video/mp4\">This browser cannot play the local MP4.</video></details>",
                            index + 1,
                            index + 1
                        )?;
                    }
                    out.push_str("</details></li>\n");
                }
                out.push_str("</ul>\n");
            }
            out.push_str("</details></section>\n");
        }
        writeln!(
            out,
            "</main><footer><strong>Private snapshot:</strong> File names and fingerprints are shown. Re-run the inspection after changes. Plan SHA-256: <code>{}</code></footer></body></html>",
            escape(self.plan_sha256)
        )?;
        Ok(out)
    }
}
