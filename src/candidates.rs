//! Deterministic visual-activity ranking without transcripts, faces or a model.
use crate::{Result, clip, fail, format_json};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

const STEP: u64 = clip::THUMB_INTERVAL_MS;
const PIXELS: usize = clip::THUMB_PIXELS;
pub(super) const MAX_CANDIDATES: usize = 5;
const SIGNAL: usize = PIXELS / 50; // 2% of pixels changed between sampled frames.
const MOTION_CAP: usize = PIXELS / 4; // Limit the score impact of a full-frame cut.
const ALGORITHM: &str = "sampled-visual-activity-v1";

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Candidate {
    pub(super) start_ms: u64,
    pub(super) end_ms: u64,
    activity_score_permille: usize,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct CandidateReport {
    schema_version: u8,
    status: String,
    algorithm: String,
    review_basis: String,
    source_asset_sha256: String,
    pub(super) analysis_scope_sha256: String,
    pub(super) scanned_start_ms: u64,
    pub(super) scanned_end_ms: u64,
    sample_interval_ms: u64,
    sampled_frame_count: usize,
    window_ms: u64,
    pub(super) candidates: Vec<Candidate>,
    human_review_required: bool,
    provider_contacted: bool,
    published: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    schema_version: u8,
    status: &'static str,
    candidate_count: usize,
    report_sha256: String,
    provider_contacted: bool,
    published: bool,
}

fn score(frames: &[u8], start_ms: u64, window_ms: u64) -> Vec<Candidate> {
    let frames: Vec<_> = frames.chunks_exact(PIXELS).collect();
    let changes: Vec<_> = frames
        .windows(2)
        .map(|pair| {
            pair[0]
                .iter()
                .zip(pair[1])
                .filter(|(a, b)| a.abs_diff(**b) >= 10)
                .count()
        })
        .collect();
    let between = (window_ms / STEP) as usize - 1;
    let mut windows: Vec<_> = changes
        .windows(between)
        .enumerate()
        .filter(|(_, pairs)| {
            // Require sustained activity instead of ranking a single isolated cut.
            let moving = pairs.iter().filter(|&&n| n >= SIGNAL).count();
            moving >= 2 && moving * 5 >= between * 3
        })
        .map(|(i, pairs)| {
            let energy: usize = pairs.iter().map(|&count| count.min(MOTION_CAP)).sum();
            let start = start_ms + i as u64 * STEP;
            Candidate {
                start_ms: start,
                end_ms: start + window_ms,
                activity_score_permille: energy * 1000 / (MOTION_CAP * between),
            }
        })
        .collect();
    windows.sort_unstable_by_key(|c| (std::cmp::Reverse(c.activity_score_permille), c.start_ms));
    let mut selected: Vec<Candidate> = Vec::new();
    for c in windows {
        if selected
            .iter()
            .all(|prior| prior.end_ms <= c.start_ms || c.end_ms <= prior.start_ms)
        {
            selected.push(c);
            if selected.len() == MAX_CANDIDATES {
                break;
            }
        }
    }
    selected
}

pub(super) fn verify_report(
    packet: &clip::Packet,
    duration: u64,
    data: &[u8],
) -> Result<CandidateReport> {
    let report: CandidateReport = serde_json::from_slice(data)
        .map_err(|_| "invalid ranked candidate report JSON or schema")?;
    if report.schema_version != 1
        || report.status
            != if report.candidates.is_empty() {
                "no-sustained-activity"
            } else {
                "candidates-for-review"
            }
        || report.algorithm != ALGORITHM
        || report.review_basis != "local-attestations-not-provider-verified"
        || report.source_asset_sha256 != packet.source_asset_sha256
        || report.analysis_scope_sha256 != packet.analysis_scope_sha256(report.window_ms)?
        || report.scanned_start_ms != packet.start_ms
        || report.scanned_end_ms != packet.start_ms + duration / STEP * STEP
        || report.sample_interval_ms != STEP
        || report.sampled_frame_count as u64 != duration / STEP
        || !(1000..=duration).contains(&report.window_ms)
        || report.window_ms % STEP != 0
        || report.candidates.len() > MAX_CANDIDATES
        || !report.human_review_required
        || report.provider_contacted
        || report.published
    {
        return fail("ranked candidate report does not match the reviewed source and scan scope");
    }
    let mut prior: Vec<&Candidate> = Vec::new();
    for candidate in &report.candidates {
        if candidate.start_ms < report.scanned_start_ms
            || candidate.end_ms > report.scanned_end_ms
            || candidate.end_ms.checked_sub(candidate.start_ms) != Some(report.window_ms)
            || (candidate.start_ms - report.scanned_start_ms) % STEP != 0
            || !(1..=1000).contains(&candidate.activity_score_permille)
            || prior
                .iter()
                .any(|c| candidate.start_ms < c.end_ms && c.start_ms < candidate.end_ms)
            || prior.last().is_some_and(|p| {
                (std::cmp::Reverse(p.activity_score_permille), p.start_ms)
                    > (
                        std::cmp::Reverse(candidate.activity_score_permille),
                        candidate.start_ms,
                    )
            })
        {
            return fail(
                "ranked report contains an invalid, overlapping or out-of-order candidate",
            );
        }
        prior.push(candidate);
    }
    Ok(report)
}

pub fn run(
    rights: &Path,
    source: &Path,
    output: &Path,
    ffmpeg: &Path,
    ffprobe: &Path,
    window_ms: u64,
) -> Result<Receipt> {
    let packet = clip::load_packet(rights)?;
    let duration = packet.approved_duration(clip::epoch_now()?)?;
    if !(1000..=duration).contains(&window_ms) || window_ms % STEP != 0 {
        return fail(
            "candidate window must be at least 1000 ms, a multiple of 250 ms, and inside the reviewed interval",
        );
    }
    let frames = clip::sample_reviewed_video(&packet, source, output, ffmpeg, ffprobe, duration)?;
    let candidates = score(&frames, packet.start_ms, window_ms);
    let scope = packet.analysis_scope_sha256(window_ms)?;
    let status = if candidates.is_empty() {
        "no-sustained-activity"
    } else {
        "candidates-for-review"
    };
    let candidate_count = candidates.len();
    let report = format_json(&CandidateReport {
        schema_version: 1,
        status: status.into(),
        algorithm: ALGORITHM.into(),
        review_basis: "local-attestations-not-provider-verified".into(),
        source_asset_sha256: packet.source_asset_sha256.clone(),
        analysis_scope_sha256: scope,
        scanned_start_ms: packet.start_ms,
        scanned_end_ms: packet.start_ms + duration / STEP * STEP,
        sample_interval_ms: STEP,
        sampled_frame_count: frames.len() / PIXELS,
        window_ms,
        candidates,
        human_review_required: true,
        provider_contacted: false,
        published: false,
    })?;
    clip::write_export(&packet, clip::Export::Candidates, output, &report)?;
    Ok(Receipt {
        schema_version: 1,
        status,
        candidate_count,
        report_sha256: format!("{:x}", Sha256::digest(report)),
        provider_contacted: false,
        published: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_still_frames_and_a_single_scene_cut() {
        let still = vec![0; 8 * PIXELS];
        assert!(score(&still, 0, 1000).is_empty());
        let mut cut = still;
        cut[4 * PIXELS..].fill(80);
        assert!(score(&cut, 0, 1000).is_empty());
    }

    #[test]
    fn ranks_ties_by_source_time_and_drops_overlapping_windows() {
        let frames: Vec<_> = [0, 30, 70, 120, 0, 30, 70, 120]
            .into_iter()
            .flat_map(|shade| [shade; PIXELS])
            .collect();
        let found = score(&frames, 2125, 1000);
        assert_eq!(
            found,
            [
                Candidate {
                    start_ms: 2125,
                    end_ms: 3125,
                    activity_score_permille: 1000
                },
                Candidate {
                    start_ms: 3125,
                    end_ms: 4125,
                    activity_score_permille: 1000
                },
            ]
        );
    }
}
