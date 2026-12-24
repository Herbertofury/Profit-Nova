# Profit Nova

A local-first operations workspace for turning research into real, reviewable work: original video and digital products, authorized quality assurance, and simulation-first market research.

**Start here:** [Project wiki](https://github.com/Herbertofury/Profit-Nova/wiki) · [Build status and roadmap](https://github.com/Herbertofury/Profit-Nova/issues) · [Integration evidence](research/INTEGRATION-MATRIX.md)

## Launch Desk

The [Launch Desk](https://herbertofury.github.io/Profit-Nova/launch-desk.html) tracks six launch
checks, explicitly entered per-sale cost estimates and optional owner-reported payouts without
connecting an account. Save locally, export a JSON copy, or import a version 1 launch-notes export
into the current tab after confirmation. Imports do not replace saved browser notes until you
explicitly save, and imported payout amounts stay unconfirmed until you check your records again.
Keep exports private; no account, transaction or customer identifiers belong in the file.

## Creator Studio CLI

The local CLI produces an editable shot list, draft WebVTT captions, a printable HTML handout and its Typst source, plus a SHA-256 verification manifest. It does not record, publish or connect to accounts. A separate offline command cuts an existing, rights-reviewed local MP4 into a verified vertical draft using explicitly selected FFmpeg tools. Export an optional WebVTT sidecar from text and timing you reviewed against that exact clip, then turn rights and disclosure checks into a private handoff. To find possible in/out points in quiet footage, rank local visual activity without a speech model and plan a private batch from the windows you review, and explicitly render one job or inspect the whole local batch as JSON or a collapsible offline browser report without starting work.

```sh
cargo run --locked -- plan examples/backup-restore-spot-check.json
cargo run --locked -- bundle examples/backup-restore-spot-check.json out
cargo run --locked -- verify out
```

Use a new output directory. To generate a PDF directly, add `--typst /absolute/path/to/typst` to the bundle command using a trusted local Typst executable. Keep the JSON brief and output in your own workspace.
[Full CLI reference, including offline vertical clip rendering](wiki/Creator-Studio-CLI.md).

### Unsigned portable candidates

The Creator Studio workflow makes Windows and Linux x86-64 ZIP candidates as
temporary workflow artifacts, not public releases. The ZIP contains a ready
CLI, the offline guide, notices and a synthetic demo. FFmpeg/FFprobe are
separate. For a local source build, use stable Rust, Python 3.11+ and Git:

```sh
cargo build --release --locked
python3 scripts/package_portable.py --binary target/release/profit-nova --target linux-x86_64 \
  --output Profit-Nova-Linux-x86_64.zip --ffmpeg /usr/bin/ffmpeg --ffprobe /usr/bin/ffprobe
```

On Windows use `python`, target `windows-x86_64`, binary
`target/release/profit-nova.exe` and full local tool paths. Pass both FFmpeg
paths to verify the actual unpacked workflow before writing the candidate;
leave both out for a package-only build. The archive and SHA-256 sidecar use
fresh files. The ZIP is deterministic for identical binary, notices,
content and manifest inputs; it does not promise byte-identical compilation
across compiler versions, host paths or platforms.

## What we are building

| Room | Purpose | First usable result |
| --- | --- | --- |
| Command Center | Review the opportunity, expected costs, work in progress and exact approvals. | A local mission whose input, output and state can be inspected. |
| Creator Studio | Prepare original media and useful companion digital products. | A tutorial brief, caption/shot draft and printable package ready for review. |
| QA Lab | Test authorized web, Android, iOS, desktop and game builds in isolated runners. | A reproducible test report, separate from paid human-only research. |
| Market Lab | Explore strategies with historical replay and paper simulation. | A labeled reproducible report including assumptions, costs and uncertainty. |
| Operations | Keep an auditable timeline, local workspace and approval history. | Exportable evidence that survives cancellation or restart. |

## Continuity

Profit Nova continues the **PCX-032 Profit Nova / PRJ-013 Money App / Money Rooms** project. The [earlier project wiki](https://github.com/Herbertofury/ProjectDump/blob/main/wikis/PCX-032-profit-nova.md) documents the v39 design lineage. An older runnable checkout is not verified. This repository is the dedicated public development home, not a claim of recovered binaries or full implementation.

Draft work and sandbox reports are never displayed as earnings. Live brokerage execution, payouts, account secrets and unattended public posting are not part of the first release. See the [workflow and review boundaries](wiki/Workflow-and-Review.md).
