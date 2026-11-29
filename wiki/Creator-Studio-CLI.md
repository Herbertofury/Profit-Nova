# Profit Nova · Creator Studio CLI

Turn one original tutorial brief into a recording shot list, timed draft captions, and a printable companion. All project data stays in a folder you choose. There is no account, network client, scheduler, marketplace action, revenue automation, or telemetry.

## Quick start

Build with stable Rust/Cargo (`cargo build --release --locked`). Run the executable on its own or use Cargo:

```text
profit-nova plan examples/backup-restore-spot-check.json
profit-nova bundle examples/backup-restore-spot-check.json my-backup-bundle
profit-nova verify my-backup-bundle
```

Use a **new** output folder with an existing parent. Interrupted or failed work can leave files but does not get a complete manifest; start again in a new directory. The command will never replace an existing destination or delete a failed bundle. Use an owned folder with no concurrent writers.

The bundle contains:

- `plan.json`: duration, count, and rights/disclosure flags.
- `shot-list.txt`: visual instructions and draft narration, with start/end timecodes.
- `captions-draft.vtt`: draft based on the shot durations, **not** speech recognition. Align it to the final recording and review before upload.
- `handout.html`: offline, printable companion, including a practical checklist. There are no remotely loaded fonts, scripts, or images.
- `handout.typ` and `brief.json`: editable Typst input and normalized, versioned source.
- `manifest.json`: exact file list with lengths and SHA-256 values. Verification re-derives the HTML, captions, plan and shot list; it verifies PDF size, SHA-256 and basic format if present. This is local integrity checking, not a publisher signature.

### Optional, actual PDF

Obtain the official [Typst binary](https://github.com/typst/typst/releases/tag/v0.15.1) and verify its vendor-published digest before use. Then pass its direct local executable path:

```text
profit-nova bundle examples/backup-restore-spot-check.json my-pdf-bundle --typst C:\path\to\typst.exe
profit-nova verify my-pdf-bundle
```

The app invokes the named, explicitly selected Typst program with fixed arguments, not through a shell. The brief cannot select any tool or supply commands. Typst scope is only the owned bundle, with a fixed creation timestamp and bundled fonts; review glyphs if you author in a script the selected fonts do not cover. Typst is optional and not redistributed here. The PDF is not a claim of PDF/UA conformance or a ready-to-publish listing. Video recording, marketplace/Studio integrations, and money movement are out of scope. For offline rendering from an existing source file, use the separate command below.

## Input and tests

[The schema](../brief-v1.schema.json) and [original example](../examples/backup-restore-spot-check.json) define the version 1 contract. Keep fields single-line, nonempty, and free of invisible control characters. Keep a rights note on the brief and approve realistic synthetic media disclosures before publishing anywhere.

`cargo test --locked` exercises the real CLI with isolated files and no network or accounts. Set `PROFIT_NOVA_TYPST` to a trusted local executable to also exercise actual PDF generation and repeatability. The tested Linux fixture used Rust 1.100.0 and pinned Typst 0.15.1. Build/run is not yet verified on Windows.

## Review a clipping campaign packet offline

```sh
cargo run --locked -- review-campaign examples/clip-campaign-review.json
```

The bundled packet is synthetic. Use a private copy for real work and verify
the original source, approval, current campaign rules, posting account and
platform timestamp outside Profit Nova. The command checks local attestations:
source asset and clip revision SHA-256, rights for the precise campaign and
destination, expiry, draft approval before publishing, and known submission
receipts. Use provider-issued stable post IDs, not video URLs or display names.
It applies the packet's submission window using UTC epoch seconds, not the
computer clock, so boundary cases can be replayed deterministically.

A result of `within-recorded-window` only means the packet passes these local
checks as of its supplied timestamp. It does not contact a provider, verify
a license, open or post anything, check remaining campaign budget, submit a
link, or establish payout. It does not maintain a shared receipt ledger yet;
omitted evidence cannot be discovered. Keep publishing, submission, final
approval and settled cash distinct. For a real Content Rewards campaign, see
[the current creator terms](https://contentrewards.com/terms).

## Check a local creator source before planning clips

```sh
cargo run --locked -- inspect-clip-source SOURCE.mp4 PRIVATE_WORKSPACE --ffprobe /path/to/ffprobe
```

Use a creator-owned or authorized local file and an existing private workspace.
The preflight briefly stages a private copy and reports its SHA-256, byte count,
dimensions and usable duration. It checks the renderer's H.264/AAC MP4 profile
and refuses incompatible, empty or oversized files. The source limit is 1 GiB
and eight hours; each approved ranking interval remains capped at 60 seconds.
It neither checks rights nor starts a render or contacts a provider. If the
creator supplies a trimmed excerpt, confirm highlight times against that exact
file before creating its private rights packet.

## Render a rights-reviewed local vertical clip

```sh
cargo run --locked -- render-clip RIGHTS.json SOURCE.mp4 NEW.mp4 \
  --ffmpeg /path/to/ffmpeg --ffprobe /path/to/ffprobe
```

Use a local copy of a source you reviewed and have permission to edit. Select
explicit FFmpeg/FFprobe executable files from a trusted, current [FFmpeg
distribution](https://ffmpeg.org/download.html) with the `libx264` encoder; use
`ffmpeg.exe` / `ffprobe.exe` on Windows. The CLI never looks for either on PATH,
installs software, fetches a face model, or accepts URLs or external command flags.
Use a workspace and executable paths you own, not a shared or concurrently
modified directory. This adapter is not an operating-system sandbox. Do not
run it on untrusted media with outdated tools.

**Private packet** (illustrative placeholders; keep your actual packet out of
public repositories and edit both copies of identifiers to match exactly):

```json
{
  "schemaVersion": 1,
  "campaignId": "the-reviewed-campaign",
  "sourceAssetSha256": "<64 lowercase hex characters>",
  "destination": {"platform": "youtube", "accountId": "your-reviewed-account"},
  "startMs": 2250,
  "endMs": 3750,
  "rights": {
    "evidenceId": "id-of-the-original-rights-record",
    "campaignId": "the-reviewed-campaign",
    "sourceAssetSha256": "<same source file digest>",
    "destination": {"platform": "youtube", "accountId": "your-reviewed-account"},
    "localRenderAllowed": true,
    "monetizationAllowed": true,
    "validFromUnix": 0,
    "reviewedAtUnix": 0,
    "expiresAtUnix": 0,
    "approvedStartMs": 2000,
    "approvedEndMs": 4000
  }
}
```

Use whole UTC epoch seconds for the validity and review timestamps. Zeros
above are placeholders and fail validation. Compute the exact source SHA-256
with `Get-FileHash -Algorithm SHA256 -LiteralPath SOURCE.mp4` (PowerShell;
lowercase its output) or `sha256sum SOURCE.mp4` (Linux). Obtain evidence for
editing and monetization on the exact destination and full approved interval
before filling in the attestation; this command can't verify the underlying
permission. Supported destination labels match `review-campaign`:
`youtube`, `twitch`, `instagram`, `tiktok`, `x`. Labels are scope checks,
not connected providers.

- **Input:** at most 1 GiB, 8 hours, 8,294,400 pixels and 120 fps; zero-based,
  square-pixel MP4 with one H.264 video and one AAC audio stream. Request 1–60
  seconds within the reviewed range and media duration.
- **Output:** 1080×1920 at 30 fps, H.264 + AAC, padded to preserve the full
  frame without stretching. The CLI strips source file and track metadata
  and chapters. Review the actual video and audio for private material,
  captions, accessibility, disclosure, and rights before publishing.
- **Integrity:** the bytes hashed are the bytes passed to FFmpeg. FFprobe
  checks the rendered media before an atomic, no-replace commit to the new
  filename. Use a local hard-link-capable filesystem such as ext4 or NTFS;
  FAT/exFAT and unsupported volumes fail without promoting an output. After
  forced termination a temporary sibling may remain. No existing destination
  is overwritten. The redacted JSON result provides `clipRevisionSha256`
  for the separate `review-campaign` packet; it is not upload approval.
- **Scope:** no face tracking, automatic clip choice, captions in this render,
  provider activity, posting, payout, or promised earnings. This portable
  adapter applies the full-frame contain approach reviewed in
  [Chopify](https://github.com/mehbul/chopify); it does not import its Python
  runtime or face-model downloader.

To verify the real renderer, set `PROFIT_NOVA_FFMPEG` and
`PROFIT_NOVA_FFPROBE` to absolute paths and run
`cargo test --locked --test clip_render -- --nocapture`. The test generates
only synthetic, rights-cleared input and checks the selected frames, audio,
duration, source metadata removal, no-clobber behavior, and temp cleanup.

## Export reviewed captions without changing the video

Use this for a transcript you have already reviewed against your intended clip.
It does not transcribe, translate, guess speaker names or sound effects, burn
text into the MP4, or publish anything.

1. Save stdout from the same version of `render-clip` into
   `render-receipt.json` when rendering to a new MP4. Use Bash or PowerShell 7
   and keep the JSON in UTF-8. Keep the original `RIGHTS.json`. Receipts from
   older builds without `clipScopeSha256` and `captionDurationMs` need a fresh
   render receipt.
2. Create the private UTF-8 `transcript.json` below using the two hashes from
   that receipt. Times are **source-video milliseconds**, not clip-relative.
   Replace the example text and times with words and timing you verified.
3. After reviewing the exact file, record its lowercase SHA-256 and pass it to
   the export. Any edit, even whitespace in the JSON, needs a new exact review
   and hash. On PowerShell 7 use
   `(Get-FileHash -Algorithm SHA256 -LiteralPath transcript.json).Hash.ToLowerInvariant()`;
   on Linux use `sha256sum transcript.json`.

```json
{
  "schemaVersion": 1,
  "clipRevisionSha256": "<from render-receipt.json>",
  "clipScopeSha256": "<from render-receipt.json>",
  "cues": [
    { "startMs": 2450, "endMs": 3000, "text": "I checked that the backup opens." }
  ]
}
```

```sh
cargo run --locked -- export-captions RIGHTS.json render-receipt.json draft.mp4 transcript.json NEW.vtt \
  --approved-transcript-sha256 REVIEWED_LOWERCASE_HASH
```

The exporter verifies the actual MP4 bytes and a local scope fingerprint of
the campaign, source, destination, render interval, clip bytes and verified
audio/video time. It uses the shorter of the approved interval and verified
media lengths. Only cues inside that interval appear, rebased to clip time
zero. Touching intervals are fine; overlap and out-of-order timing are
rejected. A cue crossing either boundary needs you to split/retime it or set
`"boundaryTextReviewed": true` **on that cue** after confirming every word
remains accurate in the clipped audio. It will then trim its time only.

Each cue takes one approved text line without leading/trailing whitespace,
control or invisible-format characters. The exporter escapes literal
`&`, `<`, and `>` according to the [WebVTT format](https://www.w3.org/TR/webvtt1/).
It wraps at an existing word space to no more than two 42-character lines
without paraphrasing; split oversized cues in the transcript rather than
accepting guessed breaks. Up to 2,048 cues and 256 KiB per transcript. Some
scripts have no eligible ASCII space or rely on invisible shaping characters;
this first exporter may require differently segmented cues for those scripts.

The new sidecar is committed atomically, never overwritten, and requires a
local hard-link-capable filesystem. Its `NOTE` carries only the matching
clip and scope hashes, not source IDs or account names. The JSON receipt
identifies the approved transcript and generated VTT by hash. Local
fingerprints are not signed rights or publication evidence. Preview the
captions in a player with the MP4 before you share them.

## Prepare a private clip handoff

Save the UTF-8 JSON stdout from both the render and the caption export. Watch
the exact MP4 with its sidecar, check all audio (including music and effects),
visibility of private material, current permission and any required credits or
disclosures. These are operator checks. Profit Nova cannot independently
verify rights, revocations, music licensing, or whether disclosure is required.

Create a private review packet. The example values below describe synthetic
material and are **not** default decisions for a real clip. Use the exact
clip hashes from the render receipt, the VTT hash from the caption receipt,
and your actual reviewed time in Unix seconds:

```json
{
  "schemaVersion": 1,
  "clipScopeSha256": "<from render receipt>",
  "clipRevisionSha256": "<from render receipt>",
  "captionsSha256": "<from caption receipt>",
  "reviewedAtUnix": 0,
  "checks": {
    "rightsStatus": "confirmed-not-revoked",
    "audioRights": "confirmed",
    "captionAccuracy": "confirmed",
    "visiblePrivacy": "confirmed",
    "attribution": {"status": "required", "text": "Approved credit wording."},
    "sponsorDisclosure": {"status": "not-required"},
    "syntheticDisclosure": {"status": "required", "text": "Synthetic demonstration."}
  }
}
```

Set uncertain checks to `needs-review` (for attribution and disclosure, use
`{"status":"needs-review"}`), and record known revoked rights with `revoked`.
Never mark a check confirmed because the example does. A required credit or
disclosure needs its approved wording. Keep reviews and handoffs in a private
folder; they may contain account and attribution details.

```sh
cargo run --locked -- prepare-clip-handoff RIGHTS.json render-receipt.json draft.mp4 \
  caption-receipt.json captions.vtt review.json NEW-HANDOFF.json --review-sha256 REVIEWED_LOWERCASE_HASH
```

Calculate the supplied SHA-256 against the version of `review.json` you reviewed.
The command verifies the actual MP4 and VTT, checks their scope and review,
and writes fresh JSON without overwriting any file. The terminal receipt
only reports outcome, remaining check keys, and the handoff digest.

- **Needs operator review:** the private JSON records all outstanding checks.
  There is no draft approval. Review again and choose a new output filename.
- **Locally reviewed:** all checks are confirmed in the packet. Copy the
  `draftApproval` object into the private `review-campaign` packet if that
  workflow applies. This alone leaves that workflow waiting for verified
  publication evidence. Recheck current permissions and platform rules
  before any real publish or submit step.
- **Refused:** revoked or expired rights, changed assets or hashes, and
  inconsistent scope never produce a handoff. No platform was contacted,
  nothing was posted or submitted, and no payment was verified.

## Find candidate in/out points in quiet footage

Use the same private rights packet and exact source file as `render-clip`.
Set the packet's `startMs` / `endMs` to the authorized interval you want to
inspect (up to 60 seconds, within its existing approved bounds). Then run:

```sh
cargo run --locked -- rank-clip-candidates RIGHTS.json SOURCE.mp4 NEW.json \
  --window-ms 8000 --ffmpeg /path/to/ffmpeg --ffprobe /path/to/ffprobe
```

The window is a fixed proposed duration, at least 1,000 ms and a multiple of
250 ms, no longer than the inspected interval. Pick a shorter window when
inspecting a shorter source range. The tool verifies the source digest and
permission before analyzing, using only the same supported local H.264/AAC
MP4 profile as the renderer. A silent AAC track is supported.

- **What it ranks:** repeated visual changes in tiny grayscale samples taken
  four times a second. One isolated cut is insufficient. Candidates are
  sorted by activity (earliest breaks ties) and the report selects at most
  five non-overlapping windows. The score is visual change, not editorial
  quality, viewer interest, eligibility, or money. Quiet, still, or
  slower-paced footage may yield no candidates. No audio analysis, model,
  downloaded footage, publishing, or account operation is involved.
- **What to edit:** preview a candidate in your own editor and listen for
  clean boundaries. Copy its source-relative `startMs` and `endMs` into a
  separate copy of the rights packet, adjust them by hand within the
  approved range, then run `render-clip`. Keep the original permission
  fields unchanged. The candidate file is advisory and does not approve a
  render, caption, or post.
- **What stays local:** the fresh, atomically written report contains the
  analyzed source and scope hashes, actual sampled range, scores, and in/out
  points, not paths, raw account or campaign IDs, thumbnails, or text from
  the video. The local temporary source copy is cleaned up on normal exit;
  only in-memory thumbnails are analyzed. Use a local hard-link-capable
  workspace. Repeat analysis on another explicitly reviewed interval when
  checking long material; this command does not scan a full VOD automatically.

## Plan a private batch from reviewed candidates

Review the ranked video windows yourself and choose up to five. Copy the
`reportSha256` from the ranking command's JSON receipt into
`candidateReportSha256` below. Candidate numbers are **one-based and in the
order stored in that exact ranking file**, not chronological order.

```json
{
  "schemaVersion": 1,
  "candidateReportSha256": "<exact ranked report SHA-256>",
  "choices": [
    {"candidateNumber": 1, "startMs": 2125, "endMs": 3625},
    {"candidateNumber": 2, "startMs": 6125, "endMs": 7625}
  ]
}
```

Set both in/out times for every choice, even unchanged. Times are
source-relative milliseconds. Each edit must retain some time within its
selected candidate, stay inside the **actually sampled** scan interval and
pass the existing per-clip permission and duration checks. Do not repeat
a candidate or select overlapping edited windows. Adjacent windows are
allowed. Review and hash the exact bytes of your UTF-8 `selection.json`
before running:

```sh
cargo run --locked -- plan-clip-batch RIGHTS.json SOURCE.mp4 candidates.json selection.json NEW-BATCH.json \
  --selection-sha256 REVIEWED_LOWERCASE_HASH
```

The planner verifies the actual MP4 SHA-256 and both JSON identities,
validates each edit with an unchanged copy of its permissions, and writes a
private plan sorted by in point. The same job keeps its ID and suggested
`outputLeaf` even when the selection order changes. Repeating the exact
plan at the same destination returns `identical-batch-already-planned`
without writing again. Distinct content never overwrites an existing plan.

To render an item, save its `renderPacket` object to a separate private
UTF-8 JSON file and pass it with the same source MP4 and suggested
`outputLeaf` to `render-clip`. That command checks rights again and never
overwrites an existing render. The plan itself does not run a queue; the command below can explicitly
render or verify any one planned job. It contains private destination and rights
details; keep it out of public repos. There is no draft approval, provider
contact, automatic rendering or publishing in this command.

### Run or resume one planned job

Use the original private `RIGHTS.json` and source MP4, the unchanged batch
plan and its exact `planSha256` from the planner receipt, and a `jobId` in
that plan. Create one owned local workspace on a hard-link-capable filesystem.
Run the command only for a job you intend to render:

```sh
cargo run --locked -- run-planned-clip RIGHTS.json SOURCE.mp4 PLAN.json WORKSPACE \
  --job-id JOB_ID --plan-sha256 PLAN_SHA256 --ffmpeg /path/to/ffmpeg --ffprobe /path/to/ffprobe
```

| State | What happens |
| --- | --- |
| New job | Reserves `job-JOB_ID`, renders the checked MP4 with the existing renderer, and saves `render-receipt.json` last. Reports verified completion only after reading both back and checking the exact clip bytes and scope. |
| Already verified | Rechecks current rights, source digest, stored receipt, and exact MP4 bytes. Returns the existing clip without launching a media tool or rewriting anything. |
| Incomplete or conflicting | Stops without replacing or adopting an artifact. Check whether a render is still active. Only if it has stopped, move the incomplete job folder aside yourself before rerunning; keep the old data for review. |

Two invocations cannot both reserve the same new job. Use the returned
`outputFolder`, `outputLeaf`, and `receiptLeaf` to continue with
`export-captions` for that exact clip. A local render receipt is not draft
approval, publication evidence, or payout verification. This command does
not launch the other jobs in the plan or connect to a provider.

### Inspect the entire batch without starting jobs

```sh
cargo run --locked -- inspect-clip-batch RIGHTS.json SOURCE.mp4 PLAN.json WORKSPACE \
  --plan-sha256 PLAN_SHA256
```

Use the same current rights, exact source MP4, original batch and workspace
as `run-planned-clip`. The command checks their identities and reports one
state per job without launching FFmpeg, creating folders, or rewriting
artifacts. It is a point-in-time read, not a way to detect a running process.

| State | Meaning |
| --- | --- |
| `missing` | No deterministic job folder exists. |
| `incomplete` | The folder exists but one or both expected files are missing. It may still be rendering. |
| `conflicting` | An existing path is not an expected regular file or directory, or its media and receipt cannot be verified together. Inspect the files yourself. Nothing was replaced. |
| `verified` | The persisted receipt matches the job scope and exact MP4 bytes. Only these jobs are counted verified. |

The report includes the verified clip digest only for jobs in that last
state. A verified local render is not draft approval, publication or payment.


### Review a batch in a browser without uploading it

Run the same inspection with `--html` and save the output to a new local file.
Open it in your browser for a compact, collapsible overview of verified,
conflicting, incomplete and missing jobs. It uses no scripts, media links or
network requests. The output includes local filenames and file fingerprints;
keep it private. The report is a snapshot, not approval, so re-run inspection
after changes. The default command still prints the original JSON.

```sh
profit-nova inspect-clip-batch RIGHTS.json SOURCE.mp4 PLAN.json WORKSPACE \
  --plan-sha256 HASH --html > batch-review.html
```

### Play verified clips in the private batch workspace

```sh
profit-nova inspect-clip-batch RIGHTS.json SOURCE.mp4 PLAN.json WORKSPACE \
  --plan-sha256 HASH --preview-html review-first.html
```

Open the new HTML file **from that same workspace**. Expand a verified job and choose **Preview clip**, then press Play. The page references the already-rendered local MP4; it does not copy, transcode, autoplay, or upload it. Missing, conflicting and incomplete jobs have no player. Only file-scheme video sources are allowed; the page has no script or external requests and is not intended to be served online.

The filename must be a new workspace leaf such as `review-first.html`; the command refuses overwrites. The report checks the exact render and receipt when generated. If the files change, generate a fresh review before playback. Neither the report nor watching the clip approves publication. Use the original `--html` flag when you want a static report without video links.
