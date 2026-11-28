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

The app invokes the named, explicitly selected Typst program with fixed arguments, not through a shell. The brief cannot select any tool or supply commands. Typst scope is only the owned bundle, with a fixed creation timestamp and bundled fonts; review glyphs if you author in a script the selected fonts do not cover. Typst is optional and not redistributed here. The PDF is not a claim of PDF/UA conformance or a ready-to-publish listing. Video recording, FFmpeg media verification and rendering, marketplace/Studio integrations, and money movement are out of scope.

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
