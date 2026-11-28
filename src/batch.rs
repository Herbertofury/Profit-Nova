//! An explicitly edited private render plan. Nothing is rendered or approved here.
use crate::{Result, campaign, candidates, clip, fail, format_json, read_limited};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

const MAX_PRIVATE_JSON: u64 = 64 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Choice {
    candidate_number: usize,
    start_ms: u64,
    end_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Selection {
    schema_version: u8,
    candidate_report_sha256: String,
    choices: Vec<Choice>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Job {
    candidate_number: usize,
    candidate_start_ms: u64,
    candidate_end_ms: u64,
    job_id: String,
    output_leaf: String,
    render_packet: clip::Packet,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Plan<'a> {
    schema_version: u8,
    status: &'static str,
    source_asset_sha256: &'a str,
    candidate_report_sha256: &'a str,
    selection_sha256: &'a str,
    analysis_scope_sha256: &'a str,
    jobs: &'a [Job],
    draft_approved: bool,
    rendered: bool,
    provider_contacted: bool,
    published: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    schema_version: u8,
    status: &'static str,
    job_count: usize,
    plan_sha256: String,
    draft_approved: bool,
    rendered: bool,
    provider_contacted: bool,
    published: bool,
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn local_json(path: &Path, label: &str) -> Result<Vec<u8>> {
    read_limited(&clip::local_path(path)?, MAX_PRIVATE_JSON)
        .map_err(|_| format!("{label} must be a bounded local regular JSON file").into())
}

pub fn run(
    rights: &Path,
    source: &Path,
    report_file: &Path,
    selection_file: &Path,
    output: &Path,
    approved_sha: &str,
) -> Result<Receipt> {
    if !output
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        return fail("output needs a fresh batch JSON filename");
    }
    if !campaign::digest(approved_sha) {
        return fail("selection SHA-256 must be 64 lowercase hexadecimal characters");
    }
    let packet = clip::load_packet(rights)?;
    let now = clip::epoch_now()?;
    let duration = packet.approved_duration(now)?;
    let selection_bytes = local_json(selection_file, "operator selection")?;
    if hash(&selection_bytes) != approved_sha {
        return fail("operator selection bytes differ from the supplied SHA-256");
    }
    let selection: Selection = serde_json::from_slice(&selection_bytes)
        .map_err(|_| "invalid batch selection JSON or schema")?;
    if selection.schema_version != 1
        || !(1..=candidates::MAX_CANDIDATES).contains(&selection.choices.len())
        || !campaign::digest(&selection.candidate_report_sha256)
    {
        return fail(
            "batch selection needs 1 to 5 explicit candidate choices and the exact report SHA-256",
        );
    }
    let report_bytes = local_json(report_file, "ranked candidate report")?;
    if hash(&report_bytes) != selection.candidate_report_sha256 {
        return fail("ranked candidate report bytes differ from the selected report SHA-256");
    }
    let report = candidates::verify_report(&packet, duration, &report_bytes)?;
    let mut jobs: Vec<Job> = Vec::new();
    for chosen in selection.choices {
        let candidate = chosen
            .candidate_number
            .checked_sub(1)
            .and_then(|index| report.candidates.get(index))
            .ok_or("selected candidate number is not in this ranked report")?;
        if jobs
            .iter()
            .any(|job| job.candidate_number == chosen.candidate_number)
        {
            return fail("select each ranked candidate at most once");
        }
        if chosen.start_ms < report.scanned_start_ms
            || chosen.end_ms > report.scanned_end_ms
            || chosen.end_ms <= candidate.start_ms
            || chosen.start_ms >= candidate.end_ms
        {
            return fail(
                "edited in/out must stay inside the scanned interval and touch actual time inside its selected candidate",
            );
        }
        let render_packet = packet.edited(chosen.start_ms, chosen.end_ms, now)?;
        let job_id = render_packet.render_job_id()?;
        jobs.push(Job {
            candidate_number: chosen.candidate_number,
            candidate_start_ms: candidate.start_ms,
            candidate_end_ms: candidate.end_ms,
            output_leaf: format!("clip-{job_id}.mp4"),
            job_id,
            render_packet,
        });
    }
    jobs.sort_unstable_by_key(|job| job.render_packet.start_ms);
    if jobs
        .windows(2)
        .any(|w| w[1].render_packet.start_ms < w[0].render_packet.end_ms)
    {
        return fail(
            "edited clip windows overlap; adjust them before planning to avoid duplicate footage",
        );
    }
    clip::verify_source_bytes(&packet, source)?;
    let data = format_json(&Plan {
        schema_version: 1,
        status: "local-batch-planned",
        source_asset_sha256: &packet.source_asset_sha256,
        candidate_report_sha256: &selection.candidate_report_sha256,
        selection_sha256: approved_sha,
        analysis_scope_sha256: &report.analysis_scope_sha256,
        jobs: &jobs,
        draft_approved: false,
        rendered: false,
        provider_contacted: false,
        published: false,
    })?;

    // An exact same-destination replay is a read-only success. A changed or
    // unrelated file is never overwritten, including a race with a writer.
    let state = match clip::write_export(&packet, clip::Export::Batch, output, &data) {
        Ok(()) => "local-batch-planned",
        Err(e) => {
            if local_json(output, "existing batch plan").ok().as_deref() != Some(data.as_slice()) {
                return Err(e);
            }
            packet.approved_duration(clip::epoch_now()?)?;
            "identical-batch-already-planned"
        }
    };
    Ok(Receipt {
        schema_version: 1,
        status: state,
        job_count: jobs.len(),
        plan_sha256: hash(&data),
        draft_approved: false,
        rendered: false,
        provider_contacted: false,
        published: false,
    })
}
