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
