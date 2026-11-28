//! Offline decision over a locally prepared clipping workflow packet.
//! Records are attestations, not authenticated provider events.
use serde::{Deserialize, Serialize};

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Destination {
    platform: Platform,
    account_id: String,
}

impl Destination {
    pub(super) fn valid(&self) -> bool {
        id(&self.account_id)
    }
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Platform {
    Youtube,
    Twitch,
    Instagram,
    Tiktok,
    X,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Rights {
    campaign_id: String,
    evidence_id: String,
    source_asset_sha256: String,
    destination: Destination,
    monetization_allowed: bool,
    valid_from_unix: u64,
    expires_at_unix: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct DraftApproval {
    campaign_id: String,
    revision_sha256: String,
    destination: Destination,
    approved_at_unix: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Publication {
    post_id: String,
    revision_sha256: String,
    destination: Destination,
    published_at_unix: Option<u64>,
    timestamp_evidence_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Submission {
    campaign_id: String,
    platform: Platform,
    post_id: String,
    receipt_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Packet {
    schema_version: u8,
    campaign_id: String,
    source_asset_sha256: String,
    clip_revision_sha256: String,
    destination: Destination,
    submission_window_seconds: u32,
    as_of_unix: u64,
    rights: Option<Rights>,
    draft_approval: Option<DraftApproval>,
    publication: Option<Publication>,
    recorded_submissions: Vec<Submission>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Decision {
    InvalidPacket,
    NeedsRightsEvidence,
    RightsScopeMismatch,
    RightsOutsideWindow,
    NeedsMatchingDraftApproval,
    NeedsPublicationEvidence,
    PublicationScopeMismatch,
    PublicationTimeUnconfirmed,
    AlreadyRecorded,
    ConflictingPostRecord,
    SubmissionWindowExpired,
    WithinRecordedWindow,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    schema_version: u8,
    decision: Decision,
    review_basis: &'static str,
    provider_contacted: bool,
    submission_performed: bool,
    payout_verified: bool,
}

pub(super) fn id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
}

pub(super) fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn decide(p: &Packet) -> Decision {
    use Decision::*;
    if p.schema_version != 1
        || !id(&p.campaign_id)
        || !id(&p.destination.account_id)
        || !digest(&p.clip_revision_sha256)
        || !digest(&p.source_asset_sha256)
        || p.as_of_unix == 0
        || !(1..=86_400).contains(&p.submission_window_seconds)
        || p.recorded_submissions.len() > 1000
        || p.recorded_submissions
            .iter()
            .any(|s| !id(&s.campaign_id) || !id(&s.post_id) || !id(&s.receipt_id))
    {
        return InvalidPacket;
    }
    let Some(rights) = &p.rights else {
        return NeedsRightsEvidence;
    };
    if !id(&rights.evidence_id)
        || rights.campaign_id != p.campaign_id
        || !rights.monetization_allowed
        || rights.source_asset_sha256 != p.source_asset_sha256
        || rights.destination != p.destination
    {
        return RightsScopeMismatch;
    }
    if rights.valid_from_unix == 0
        || p.as_of_unix < rights.valid_from_unix
        || p.as_of_unix >= rights.expires_at_unix
    {
        return RightsOutsideWindow;
    }
    let Some(approved) = &p.draft_approval else {
        return NeedsMatchingDraftApproval;
    };
    if approved.campaign_id != p.campaign_id
        || approved.revision_sha256 != p.clip_revision_sha256
        || approved.destination != p.destination
        || !(rights.valid_from_unix..=p.as_of_unix).contains(&approved.approved_at_unix)
    {
        return NeedsMatchingDraftApproval;
    }
    let Some(post) = &p.publication else {
        return NeedsPublicationEvidence;
    };
    if !id(&post.post_id)
        || post.revision_sha256 != p.clip_revision_sha256
        || post.destination != p.destination
    {
        return PublicationScopeMismatch;
    }
    let Some(published) = post.published_at_unix else {
        return PublicationTimeUnconfirmed;
    };
    if !post.timestamp_evidence_id.as_deref().is_some_and(id)
        || !(approved.approved_at_unix..=p.as_of_unix).contains(&published)
    {
        return PublicationTimeUnconfirmed;
    }
    let mut previous = p
        .recorded_submissions
        .iter()
        .filter(|s| s.platform == p.destination.platform && s.post_id == post.post_id);
    if let Some(receipt) = previous.next() {
        return if receipt.campaign_id != p.campaign_id || previous.next().is_some() {
            ConflictingPostRecord
        } else {
            AlreadyRecorded
        };
    }
    // The subtractions are bounded by the ordering check above.
    if p.as_of_unix - published > u64::from(p.submission_window_seconds) {
        SubmissionWindowExpired
    } else {
        WithinRecordedWindow
    }
}

pub fn review(packet: &Packet) -> Review {
    Review {
        schema_version: 1,
        decision: decide(packet),
        review_basis: "local-attestations-not-provider-verified",
        provider_contacted: false,
        submission_performed: false,
        payout_verified: false,
    }
}
