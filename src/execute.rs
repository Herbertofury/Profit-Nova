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
    let now = clip::epoch_now()?;
    authority.approved_duration(now)?;
    let jobs = batch::load_plan_jobs(&authority, plan, plan_sha256, now)?;
    let workspace = checked_workspace(workspace)?;
    clip::verify_source_bytes(&authority, source)?;

    let mut counts = Counts::default();
    let mut report = Vec::with_capacity(jobs.len());
    for job in jobs {
        let paths = JobPaths::new(&workspace, &job);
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
