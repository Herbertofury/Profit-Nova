//! Local pre-publication checklist bound to the actual MP4, VTT and review.
use crate::{Result, campaign, captions, clip, fail, format_json, read_limited};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum RightsStatus {
    ConfirmedNotRevoked,
    NeedsReview,
    Revoked,
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Check {
    Confirmed,
    NeedsReview,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "kebab-case", deny_unknown_fields)]
enum Disclosure {
    NeedsReview {},
    NotRequired {},
    Required { text: String },
}

impl Disclosure {
    fn needs_review(&self, name: &str) -> Result<bool> {
        if let Self::Required { text } = self {
            if text.is_empty()
                || text != text.trim()
                || text.chars().count() > 420
                || text.chars().any(captions::unsafe_text_char)
            {
                return fail(&format!(
                    "{name} requires approved plain-text wording up to 420 characters"
                ));
            }
        }
        Ok(matches!(self, Self::NeedsReview {}))
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Checks {
    rights_status: RightsStatus,
    audio_rights: Check,
    caption_accuracy: Check,
    visible_privacy: Check,
    attribution: Disclosure,
    sponsor_disclosure: Disclosure,
    synthetic_disclosure: Disclosure,
}

impl Checks {
    fn needed(&self) -> Result<Vec<&'static str>> {
        if self.rights_status == RightsStatus::Revoked {
            return fail("rights were recorded as revoked; do not hand off this clip");
        }
        Ok([
            (
                "rights-status",
                self.rights_status == RightsStatus::NeedsReview,
            ),
            ("audio-rights", self.audio_rights == Check::NeedsReview),
            (
                "caption-accuracy",
                self.caption_accuracy == Check::NeedsReview,
            ),
            (
                "visible-privacy",
                self.visible_privacy == Check::NeedsReview,
            ),
            ("attribution", self.attribution.needs_review("attribution")?),
            (
                "sponsor-disclosure",
                self.sponsor_disclosure.needs_review("sponsor disclosure")?,
            ),
            (
                "synthetic-disclosure",
                self.synthetic_disclosure
                    .needs_review("synthetic disclosure")?,
            ),
        ]
        .into_iter()
        .filter_map(|(name, pending)| pending.then_some(name))
        .collect())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Review {
    schema_version: u8,
    clip_scope_sha256: String,
    clip_revision_sha256: String,
    captions_sha256: String,
    reviewed_at_unix: u64,
    checks: Checks,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Handoff<'a> {
    schema_version: u8,
    status: &'static str,
    review_basis: &'static str,
    clip_scope_sha256: &'a str,
    clip_revision_sha256: &'a str,
    captions_sha256: &'a str,
    review_sha256: &'a str,
    reviewed_at_unix: u64,
    checks: &'a Checks,
    review_needed: &'a [&'static str],
    draft_approval: Option<serde_json::Value>,
    provider_contacted: bool,
    published: bool,
    payout_verified: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    schema_version: u8,
    status: &'static str,
    review_needed: Vec<&'static str>,
    handoff_sha256: String,
    provider_contacted: bool,
    published: bool,
    payout_verified: bool,
}

pub fn run(paths: [&Path; 7], approval: &str) -> Result<Receipt> {
    let [
        rights,
        render,
        media,
        caption_receipt,
        sidecar,
        review_path,
        output,
    ] = paths;
    if !campaign::digest(approval) {
        return fail("review SHA-256 must be 64 lowercase hexadecimal characters");
    }
    let packet = clip::load_packet(rights)?;
    let now = clip::epoch_now()?;
    let duration = packet.approved_duration(now)?;
    let review_bytes = read_limited(&clip::local_path(review_path)?, 32 * 1024)
        .map_err(|_| "review must be a local regular JSON file no larger than 32 KiB")?;
    if format!("{:x}", Sha256::digest(&review_bytes)) != approval {
        return fail("review bytes differ from the supplied SHA-256");
    }
    let review: Review = serde_json::from_slice(&review_bytes)
        .map_err(|_| "invalid handoff review JSON or schema")?;
    if review.schema_version != 1 || review.reviewed_at_unix > now {
        return fail("invalid handoff review schema or future-dated review");
    }
    packet.approved_duration(review.reviewed_at_unix)?;
    let pending = review.checks.needed()?;
    let clip = clip::verify_render(&packet, render, media, duration)?;
    let captions = captions::verify_export(caption_receipt, sidecar, &clip)?;
    if review.clip_scope_sha256 != clip.clip_scope_sha256
        || review.clip_revision_sha256 != clip.clip_revision_sha256
        || review.captions_sha256 != captions.captions_sha256
    {
        return fail("operator review does not match the exact scoped MP4 and caption revision");
    }
    let ready = pending.is_empty();
    let state = if ready {
        "locally-reviewed"
    } else {
        "needs-operator-review"
    };
    let bytes = format_json(&Handoff {
        schema_version: 1,
        status: state,
        review_basis: "local-attestations-not-provider-verified",
        clip_scope_sha256: &clip.clip_scope_sha256,
        clip_revision_sha256: &clip.clip_revision_sha256,
        captions_sha256: &captions.captions_sha256,
        review_sha256: approval,
        reviewed_at_unix: review.reviewed_at_unix,
        checks: &review.checks,
        review_needed: &pending,
        draft_approval: ready
            .then(|| packet.draft_approval(&clip.clip_revision_sha256, review.reviewed_at_unix)),
        provider_contacted: false,
        published: false,
        payout_verified: false,
    })?;
    clip::write_export(&packet, clip::Export::Handoff, output, &bytes)?;
    Ok(Receipt {
        schema_version: 1,
        status: state,
        review_needed: pending,
        handoff_sha256: format!("{:x}", Sha256::digest(bytes)),
        provider_contacted: false,
        published: false,
        payout_verified: false,
    })
}
