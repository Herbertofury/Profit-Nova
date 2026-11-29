"""Generate and process only synthetic media with a verified local Profit Nova binary."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import time


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def write(path, data):
    with path.open("x", encoding="utf-8", newline="\n") as stream:
        json.dump(data, stream, indent=2)
        stream.write("\n")


def need(condition, message):
    if not condition:
        raise RuntimeError(message)


def deny_python_network(event, _args):
    if event.startswith("socket."):
        raise RuntimeError("The synthetic demo does not use a network connection")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("profit-nova", "ffmpeg", "ffprobe", "workspace"):
        parser.add_argument(f"--{name}", type=Path, required=True)
    args = parser.parse_args()
    tools = [value.resolve(strict=True) for value in (args.profit_nova, args.ffmpeg, args.ffprobe)]
    workspace = args.workspace.resolve()
    workspace.mkdir(exist_ok=False)
    sys.addaudithook(deny_python_network)

    def run(exe, *argv):
        out = subprocess.run(
            [str(exe), *map(str, argv)], cwd=workspace,
            stdin=subprocess.DEVNULL, capture_output=True, check=True, timeout=220,
        )
        return out.stdout

    tool_args = ["--ffmpeg", tools[1], "--ffprobe", tools[2]]

    def pn(*argv):
        out = json.loads(run(tools[0], *argv))
        need(not out.get("providerContacted") and not out.get("published"),
             "A local-only receipt had unexpected external state")
        return out

    for tool in tools[1:]:
        run(tool, "-version")
    run(
        tools[1], "-hide_banner", "-v", "error", "-nostdin", "-n",
        "-f", "lavfi", "-i", "color=gray:s=320x180:r=24:d=2",
        "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=24:duration=2",
        "-f", "lavfi", "-i", "color=gray:s=320x180:r=24:d=2",
        "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=24:duration=2",
        "-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo:d=8",
        "-filter_complex", "[0:v][1:v][2:v][3:v]concat=n=4:v=1:a=0[v]",
        "-map", "[v]", "-map", "4:a", "-c:v", "libx264", "-pix_fmt", "yuv420p",
        "-c:a", "aac", "synthetic.mp4",
    )
    media = pn("inspect-clip-source", "synthetic.mp4", ".", "--ffprobe", str(tools[2]))
    need(media["status"] == "compatible-source-profile" and not media["rightsChecked"]
         and media["sourceAssetSha256"] == sha(workspace / "synthetic.mp4")
         and media["sourceBytes"] == (workspace / "synthetic.mp4").stat().st_size
         and media["usableDurationMs"] == 8000 and media["maxReviewIntervalMs"] == 60000,
         "Source preflight did not verify the exact local fixture")
    write(workspace / "source-profile.json", media)
    # This explicit local fixture scope applies only to the generated color/test
    # patterns and silence. It is not an authorization template for real footage.
    now = int(time.time())
    identity = dict(
        campaignId="synthetic-offline-demo", sourceAssetSha256=sha(workspace / "synthetic.mp4"),
        destination={"platform": "youtube", "accountId": "synthetic-no-account-no-post"},
    )
    write(workspace / "rights.json", dict(
        schemaVersion=1, **identity, startMs=250, endMs=8000,
        rights=dict(**identity, localRenderAllowed=True, monetizationAllowed=True,
                    evidenceId="original-generated-synthetic-fixture", reviewedAtUnix=now,
                    validFromUnix=now - 1, expiresAtUnix=now + 1800,
                    approvedStartMs=0, approvedEndMs=8000),
    ))
    ranked = pn("rank-clip-candidates", "rights.json", "synthetic.mp4", "ranked.json",
                "--window-ms", 1750, *tool_args)
    candidates = json.loads((workspace / "ranked.json").read_text(encoding="utf-8"))["candidates"]
    need(len(candidates) == ranked["candidateCount"] == 2, "Expected two separate areas of activity")
    choices = [dict(candidateNumber=i, startMs=c["startMs"] + 125, endMs=c["endMs"] - 125)
               for i, c in enumerate(candidates, 1)]
    write(workspace / "selection.json", dict(
        schemaVersion=1, candidateReportSha256=ranked["reportSha256"], choices=choices,
    ))
    plan = pn("plan-clip-batch", "rights.json", "synthetic.mp4", "ranked.json", "selection.json",
              "batch.json", "--selection-sha256", sha(workspace / "selection.json"))
    need(plan["jobCount"] == 2 and plan["rendered"] is False, "Unexpected plan state")
    plan_doc = json.loads((workspace / "batch.json").read_text(encoding="utf-8"))
    job = plan_doc["jobs"][0]
    batch_args = ["rights.json", "synthetic.mp4", "batch.json", "."]
    plan_arg = ["--plan-sha256", plan["planSha256"]]
    execute_args = [*batch_args, "--job-id", job["jobId"], *plan_arg]
    before = pn("inspect-clip-batch", *batch_args, *plan_arg)
    need(before["counts"] == dict(missing=2, incomplete=0, conflicting=0, verified=0),
         "Unexpected initial state")
    completed = pn("run-planned-clip", *execute_args, *tool_args)
    after = pn("inspect-clip-batch", *batch_args, *plan_arg)
    need(after["counts"] == dict(missing=1, incomplete=0, conflicting=0, verified=1),
         "Incorrect verification count after render")
    html = run(tools[0], "inspect-clip-batch", *batch_args, *plan_arg, "--html")
    need(html.startswith(b"<!doctype html>") and b"Content-Security-Policy" in html
         and html.count(b'data-state="verified"') == 1 and html.count(b'data-state="missing"') == 1
         and b"<script" not in html and b"https://" not in html
         and b"synthetic-no-account-no-post" not in html, "Unexpected offline review page")
    with (workspace / "batch-review.html").open("xb") as page:
        page.write(html)
    preview = pn("inspect-clip-batch", *batch_args, *plan_arg,
                 "--preview-html", "review-playback.html")
    preview_html = (workspace / "review-playback.html").read_bytes()
    media_src = f'./{completed["outputFolder"]}/{completed["outputLeaf"]}'.encode()
    need(preview["playableJobs"] == 1 and preview["draftApproved"] is False
         and preview_html.count(b'<video controls preload="none"') == 1
         and b"media-src file:" in preview_html and media_src in preview_html
         and b"autoplay" not in preview_html and b"https://" not in preview_html,
         "Unexpected local playback page")
    replay = pn("run-planned-clip", *execute_args,
                "--ffmpeg", "nonexistent-ffmpeg", "--ffprobe", "nonexistent-ffprobe")
    need(replay["status"] == "already-verified-local", "Exact replay did not bypass media tools")
    job_folder = workspace / completed["outputFolder"]
    media = job_folder / completed["outputLeaf"]
    receipt = job_folder / completed["receiptLeaf"]
    render = json.loads(receipt.read_text(encoding="utf-8"))
    need(render["durationMs"] == 1500 and render["width"] == 1080 and render["height"] == 1920
         and render["clipRevisionSha256"] == sha(media), "Incorrect rendered media or digest")
    start = job["renderPacket"]["startMs"]
    write(workspace / "transcript.json", {
        "schemaVersion": 1,
        "clipRevisionSha256": render["clipRevisionSha256"],
        "clipScopeSha256": render["clipScopeSha256"],
        "cues": [{"startMs": start + 100, "endMs": start + 900, "text": "[Silent synthetic test footage]"}],
    })
    write(workspace / "rights-edited.json", job["renderPacket"])
    caption = pn("export-captions", "rights-edited.json", receipt, media, "transcript.json",
                 "captions.vtt", "--approved-transcript-sha256", sha(workspace / "transcript.json"))
    write(workspace / "caption-receipt.json", caption)
    need(caption["cueCount"] == 1 and caption["captionsSha256"] == sha(workspace / "captions.vtt"),
         "Caption receipt or cue is incorrect")
    write(workspace / "review.json", dict(
        schemaVersion=1, clipScopeSha256=render["clipScopeSha256"],
        clipRevisionSha256=render["clipRevisionSha256"], captionsSha256=caption["captionsSha256"],
        reviewedAtUnix=int(time.time()), checks=dict(
            rightsStatus="needs-review", audioRights="needs-review", captionAccuracy="needs-review",
            visiblePrivacy="needs-review", attribution={"status": "needs-review"},
            sponsorDisclosure={"status": "needs-review"}, syntheticDisclosure={"status": "needs-review"},
        ),
    ))
    handoff = pn("prepare-clip-handoff", "rights-edited.json", receipt, media, "caption-receipt.json",
                 "captions.vtt", "review.json", "handoff.json", "--review-sha256", sha(workspace / "review.json"))
    handoff_doc = json.loads((workspace / "handoff.json").read_text(encoding="utf-8"))
    need(handoff["status"] == "needs-operator-review" and handoff_doc["draftApproval"] is None,
         "Synthetic demo must not produce an approval")
    result = dict(syntheticOnly=True, candidateCount=ranked["candidateCount"], verifiedClipCount=1,
                  exactReplayWithoutTools=True, sourcePreflightVerified=True, playableReviewVerified=True, offlineReviewSha256=sha(workspace / "batch-review.html"),
                  captionsSha256=caption["captionsSha256"],
                  clipRevisionSha256=render["clipRevisionSha256"], draftApproved=False,
                  providerContacted=False, published=False)
    write(workspace / "RESULTS.json", result)
    print(json.dumps(result))


if __name__ == "__main__":
    main()
