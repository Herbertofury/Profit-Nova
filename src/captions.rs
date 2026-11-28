//! Exact, approved text only. This does not listen, transcribe or guess cue content.
use crate::{Result, campaign, clip, fail, read_limited};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fmt::Write, path::Path};

const MAX_TRANSCRIPT: u64 = 256 * 1024;
const MAX_CUES: usize = 2048;
const MAX_LINE: usize = 42;
const MAX_SOURCE_MS: u64 = 8 * 60 * 60 * 1000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Transcript {
    schema_version: u8,
    clip_revision_sha256: String,
    clip_scope_sha256: String,
    cues: Vec<Cue>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Cue {
    start_ms: u64,
    end_ms: u64,
    text: String,
    #[serde(default)]
    boundary_text_reviewed: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Receipt {
    schema_version: u8,
    status: String,
    cue_count: usize,
    clip_revision_sha256: String,
    clip_scope_sha256: String,
    transcript_sha256: String,
    pub(super) captions_sha256: String,
    provider_contacted: bool,
    published: bool,
}

pub(super) fn timestamp(ms: u64) -> String {
    let seconds = ms / 1000;
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60,
        ms % 1000
    )
}

pub(super) fn unsafe_text_char(c: char) -> bool {
    // Unicode 17 default-ignorable ranges, plus non-ignorable invisible
    // format/control characters and Unicode line/paragraph separators.
    // https://www.unicode.org/Public/17.0.0/ucd/DerivedCoreProperties.txt
    c.is_control()
        || matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}'
        | '\u{70f}' | '\u{890}'..='\u{891}' | '\u{8e2}' | '\u{115f}'..='\u{1160}'
        | '\u{17b4}'..='\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}'
        | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}'
        | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}'
        | '\u{110bd}' | '\u{110cd}' | '\u{13430}'..='\u{13440}' | '\u{1bca0}'..='\u{1bca3}'
        | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

fn lines(text: &str, number: usize) -> Result<(&str, Option<&str>)> {
    if text.is_empty() || text.trim() != text || text.chars().any(unsafe_text_char) {
        return fail(&format!(
            "cue {number} needs one reviewed text line without edge whitespace or hidden/control characters"
        ));
    }
    let count = text.chars().count();
    if count <= MAX_LINE {
        return Ok((text, None));
    }
    let split = text
        .char_indices()
        .enumerate()
        .filter(|&(left, (_, c))| c == ' ' && left <= MAX_LINE && count - left - 1 <= MAX_LINE)
        .filter(|&(_, (byte, _))| {
            !text[..byte].ends_with(char::is_whitespace)
                && !text[byte + 1..].starts_with(char::is_whitespace)
        })
        .min_by_key(|&(left, _)| left.abs_diff(count - left - 1));
    if let Some((_, (byte, _))) = split {
        Ok((&text[..byte], Some(&text[byte + 1..])))
    } else {
        fail(&format!(
            "cue {number} will not fit two 42-character lines at a word boundary; split it into separately timed, reviewed cues"
        ))
    }
}

fn plain_vtt(body: &mut String, line: &str) {
    for c in line.chars() {
        match c {
            '&' => body.push_str("&amp;"),
            '<' => body.push_str("&lt;"),
            '>' => body.push_str("&gt;"),
            c => body.push(c),
        }
    }
}

impl Transcript {
    fn render(&self, start: u64, duration_ms: u64) -> Result<(String, usize)> {
        if self.cues.is_empty() || self.cues.len() > MAX_CUES {
            return fail("transcript needs 1 to 2048 reviewed cues");
        }
        let end = start + duration_ms;
        let mut result = format!(
            "WEBVTT\n\nNOTE clip-revision-sha256 {}\nclip-scope-sha256 {}\n\n",
            self.clip_revision_sha256, self.clip_scope_sha256
        );
        let mut previous_end = 0;
        let mut count = 0;
        for (i, cue) in self.cues.iter().enumerate() {
            let number = i + 1;
            if cue.start_ms >= cue.end_ms || cue.end_ms > MAX_SOURCE_MS {
                return fail(&format!(
                    "cue {number} needs increasing source-relative millisecond times within eight hours"
                ));
            }
            if cue.start_ms < previous_end {
                return fail(&format!(
                    "cue {number} overlaps or precedes cue {i}; sort and correct the original timings"
                ));
            }
            previous_end = cue.end_ms;
            let (line, continuation) = lines(&cue.text, number)?;
            // The clip is [start, end). Touching its boundary is not a visible cue.
            if cue.end_ms <= start || cue.start_ms >= end {
                continue;
            }
            if (cue.start_ms < start || cue.end_ms > end) && !cue.boundary_text_reviewed {
                return fail(&format!(
                    "cue {number} crosses a clip boundary; retime/split it or explicitly confirm all its text remains accurate in the clipped audio"
                ));
            }
            let from = timestamp(cue.start_ms.max(start) - start);
            let to = timestamp(cue.end_ms.min(end) - start);
            count += 1;
            writeln!(result, "{count}\n{from} --> {to}")?;
            plain_vtt(&mut result, line);
            if let Some(second) = continuation {
                result.push('\n');
                plain_vtt(&mut result, second);
            }
            result.push_str("\n\n");
        }
        if count == 0 {
            return fail("no reviewed transcript cues land in the verified clip interval");
        }
        Ok((result, count))
    }
}

pub(super) fn verify_export(
    receipt: &Path,
    sidecar: &Path,
    clip_record: &clip::Receipt,
) -> Result<Receipt> {
    let data = read_limited(&clip::local_path(receipt)?, 16 * 1024)
        .map_err(|_| "caption receipt must be a bounded local regular JSON file")?;
    let record: Receipt =
        serde_json::from_slice(&data).map_err(|_| "invalid caption export receipt")?;
    if record.schema_version != 1
        || record.status != "caption-sidecar-local-draft"
        || record.provider_contacted
        || record.published
        || !(1..=MAX_CUES).contains(&record.cue_count)
        || record.clip_revision_sha256 != clip_record.clip_revision_sha256
        || record.clip_scope_sha256 != clip_record.clip_scope_sha256
        || !campaign::digest(&record.captions_sha256)
        || !campaign::digest(&record.transcript_sha256)
    {
        return fail("caption receipt does not match the exact rendered clip and scope");
    }
    let media = read_limited(&clip::local_path(sidecar)?, 1024 * 1024)
        .map_err(|_| "WebVTT sidecar must be a bounded local regular file")?;
    let prefix = format!(
        "WEBVTT\n\nNOTE clip-revision-sha256 {}\nclip-scope-sha256 {}\n\n",
        record.clip_revision_sha256, record.clip_scope_sha256
    );
    if !media.starts_with(prefix.as_bytes())
        || format!("{:x}", Sha256::digest(&media)) != record.captions_sha256
    {
        return fail("WebVTT bytes differ from the caption export receipt");
    }
    Ok(record)
}

pub fn run(
    rights: &Path,
    render: &Path,
    media: &Path,
    transcript: &Path,
    output: &Path,
    approved_sha: &str,
) -> Result<Receipt> {
    if !campaign::digest(approved_sha) {
        return fail("approved transcript SHA-256 must be 64 lowercase hexadecimal characters");
    }
    let packet = clip::load_packet(rights)?;
    let duration = packet.approved_duration(clip::epoch_now()?)?;
    let bytes = read_limited(&clip::local_path(transcript)?, MAX_TRANSCRIPT)
        .map_err(|_| "transcript must be a local regular JSON file no larger than 256 KiB")?;
    let transcript_sha256 = format!("{:x}", Sha256::digest(&bytes));
    if transcript_sha256 != approved_sha {
        return fail(
            "transcript bytes differ from the approved SHA-256; review again before export",
        );
    }
    let transcript: Transcript =
        serde_json::from_slice(&bytes).map_err(|_| "invalid transcript JSON or schema")?;
    let receipt = clip::verify_render(&packet, render, media, duration)?;
    if transcript.schema_version != 1
        || transcript.clip_revision_sha256 != receipt.clip_revision_sha256
        || transcript.clip_scope_sha256 != receipt.clip_scope_sha256
    {
        return fail("transcript was not reviewed for this exact clip revision and scope");
    }
    let (vtt, cue_count) = transcript.render(packet.start_ms, receipt.caption_duration_ms)?;
    let captions_sha256 = format!("{:x}", Sha256::digest(vtt.as_bytes()));
    clip::write_export(&packet, clip::Export::Captions, output, vtt.as_bytes())?;
    Ok(Receipt {
        schema_version: 1,
        status: "caption-sidecar-local-draft".into(),
        cue_count,
        clip_revision_sha256: receipt.clip_revision_sha256,
        clip_scope_sha256: receipt.clip_scope_sha256,
        transcript_sha256,
        captions_sha256,
        provider_contacted: false,
        published: false,
    })
}
