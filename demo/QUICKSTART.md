# Profit Nova · Portable Clip Studio candidate

This is an **unsigned test candidate**, not a published release or paid service.
Extract the whole ZIP to a folder you own. Run `profit-nova.exe --help` on
Windows or `./profit-nova --help` on Linux. On Linux use `chmod +x profit-nova`
if your extractor dropped the executable bit. The extracted CLI does not
require Rust, Cargo, Python, a login, or installation. Your work stays inside
the folder you select. Clip outputs require a hard-link-capable local volume
(such as NTFS on Windows or ext4 on Linux, not FAT/exFAT).

## 1. Bring your own FFmpeg and FFprobe

They are separate tools and **are not bundled**. Choose an up-to-date build
with `libx264` and AAC support from the [FFmpeg download page](https://ffmpeg.org/download.html).
The portable smoke targets FFmpeg/FFprobe 9.1 Essentials from Gyan on Windows
and the CI distribution build on Linux. Use matching binaries from the same
distribution, verify the publisher's download hash or signature where offered,
and pass their full local paths. No PATH edit or administrator rights are needed
to run a standalone binary pair. On Linux a distribution package may be
appropriate; binary candidates target x86-64 Linux with glibc, not all distros.

Clip Studio accepts a zero-based local MP4 with exactly one H.264 video stream
and one AAC audio stream, in the [supported profile](docs/Creator-Studio-CLI.md).
An OBS recording/remux can keep multiple audio tracks. Before proceeding, make
a **separate local copy** in your normal editor/exporter that includes only the
one audio track you intend to use. Inspect it in FFprobe to confirm. Profit Nova
refuses an unsupported input rather than guessing which track to keep.
Review permission and calculate the SHA-256 for the exact new MP4.

## 2. Try a synthetic workflow first

The optional demo needs Python 3.11+ (standard library only), not Rust.
Run from the extracted folder; supply an unused workspace name:

```text
python demo/clip_studio_demo.py --profit-nova ./profit-nova.exe --ffmpeg C:/Tools/ffmpeg.exe --ffprobe C:/Tools/ffprobe.exe --workspace ./demo-work
python3 demo/clip_studio_demo.py --profit-nova ./profit-nova --ffmpeg /usr/bin/ffmpeg --ffprobe /usr/bin/ffprobe --workspace ./demo-work
```

Use the line for your OS. The demo generates only silent color/motion patterns.
It ranks candidates, plans two edited clips, explicitly renders one, verifies
the persisted clip, checks a replay does not need media tools, exports a
caption, and stops at an **unapproved** private handoff. Open
`demo-work/RESULTS.json` for the summary. Use a new demo workspace each time.

## 3. Use your own rights-reviewed source

Follow the [complete offline workflow](docs/Creator-Studio-CLI.md). Review
permission, attribution, every audio track you use, captions, and applicable
disclosures yourself. The sample scope and hashes only apply to synthetic
data. No platform is contacted, no posting or approval occurs automatically,
and no payment is verified. Keep private review packets out of public repos.

The archive manifest fingerprints the exact packaged files plus the build
source/toolchain. Its contents do not replace publisher authentication.

The synthetic demo also writes `batch-review.html`. Open it locally to review
verified and missing jobs; it makes no network requests. Real reports contain
local filenames and digests and should stay private.
