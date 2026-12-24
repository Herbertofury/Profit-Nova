use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env,
    error::Error,
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
};

mod batch;
mod campaign;
mod candidates;
mod captions;
mod clip;
mod execute;
mod handoff;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const MAX_BRIEF: u64 = 262_144;
const MAX_OUTPUT: u64 = 8 * 1024 * 1024;
const PDF: &str = "handout.pdf";
const MANIFEST: &str = "manifest.json";
const PAPER: &str = include_str!("handout.typ");

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Brief {
    schema_version: u8,
    title: String,
    audience: String,
    objective: String,
    rights_note: String,
    synthetic_media_review: bool,
    shots: Vec<Shot>,
    checklist: Vec<String>,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Shot {
    seconds: u16,
    visual: String,
    narration: String,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Plan<'a> {
    schema_version: u8,
    title: &'a str,
    duration_seconds: u32,
    shot_count: usize,
    checklist_count: usize,
    rights_note: &'a str,
    synthetic_media_review: bool,
}
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct FileEntry {
    bytes: usize,
    sha256: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Manifest {
    schema_version: u8,
    renderer: String,
    #[serde(deserialize_with = "unique_manifest_files")]
    files: BTreeMap<String, FileEntry>,
}

fn unique_manifest_files<'de, D>(
    deserializer: D,
) -> std::result::Result<BTreeMap<String, FileEntry>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct UniqueFiles;
    impl<'de> serde::de::Visitor<'de> for UniqueFiles {
        type Value = BTreeMap<String, FileEntry>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a map of unique bundle filenames")
        }

        fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
        where
            A: serde::de::MapAccess<'de>,
        {
            let mut files = BTreeMap::new();
            while let Some((name, entry)) = map.next_entry::<String, FileEntry>()? {
                if files.insert(name, entry).is_some() {
                    return Err(serde::de::Error::custom("duplicate bundle manifest filename"));
                }
            }
            Ok(files)
        }
    }
    deserializer.deserialize_map(UniqueFiles)
}

fn fail<T>(message: &str) -> Result<T> {
    Err(message.to_owned().into())
}
fn validate_text(s: &str, max: usize, field: &str) -> Result<()> {
    if s.trim().is_empty() || s.chars().count() > max || s.chars().any(|c| {
        c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    }) { return fail(&format!("invalid {field}: provide one nonempty plain-text line up to {max} characters")); }
    Ok(())
}
fn validate(b: &Brief) -> Result<()> {
    if b.schema_version != 1 {
        return fail("unsupported brief schemaVersion; expected 1");
    }
    validate_text(&b.title, 90, "title")?;
    validate_text(&b.audience, 150, "audience")?;
    validate_text(&b.objective, 220, "objective")?;
    validate_text(&b.rights_note, 240, "rightsNote")?;
    if !(1..=32).contains(&b.shots.len()) {
        return fail("expected 1–32 shots");
    }
    if !(1..=7).contains(&b.checklist.len()) {
        return fail("expected 1–7 checklist steps");
    }
    for s in &b.shots {
        if !(2..=60).contains(&s.seconds) {
            return fail("each shot must be 2–60 seconds");
        }
        validate_text(&s.visual, 240, "visual")?;
        validate_text(&s.narration, 125, "narration")?;
    }
    for s in &b.checklist {
        validate_text(s, 155, "checklist step")?;
    }
    Ok(())
}
fn reparse(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        m.file_type().is_symlink() || m.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        m.file_type().is_symlink()
    }
}
fn checked(path: &Path) -> Result<PathBuf> {
    if path.as_os_str().is_empty() {
        return fail("empty path");
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()?.join(path)
    };
    if abs.components().any(|c| matches!(c, Component::ParentDir)) {
        return fail("parent path traversal is not allowed");
    }
    let original = abs.clone();
    let mut stops = abs.components().peekable();
    let mut built = PathBuf::new();
    while let Some(part) = stops.next() {
        built.push(part);
        if matches!(part, Component::Prefix(_)) {
            continue;
        }
        // The Linux/Windows root is not a user-chosen leaf.
        if matches!(part, Component::RootDir) && stops.peek().is_some() {
            continue;
        }
        let m = fs::symlink_metadata(&built)?;
        if reparse(&m) {
            return fail(&format!(
                "symlink/reparse path is not allowed: {}",
                built.display()
            ));
        }
        if stops.peek().is_some() && !m.is_dir() {
            return fail("parent component is not a directory");
        }
    }
    Ok(original)
}
fn read_limited(path: &Path, max: u64) -> Result<Vec<u8>> {
    let safe = checked(path)?;
    let m = fs::symlink_metadata(&safe)?;
    if !m.is_file() || reparse(&m) || m.len() > max {
        return fail("not a bounded regular file");
    }
    let mut out = Vec::with_capacity(m.len() as usize);
    fs::File::open(&safe)?.take(max + 1).read_to_end(&mut out)?;
    if out.len() as u64 > max {
        return fail("file grew beyond verified limit");
    }
    Ok(out)
}
fn parse_brief(data: &[u8]) -> Result<Brief> {
    let b = serde_json::from_slice(data)?;
    validate(&b)?;
    Ok(b)
}
fn format_json<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    Ok(bytes)
}
fn plan(b: &Brief) -> Plan<'_> {
    Plan {
        schema_version: 1,
        title: &b.title,
        duration_seconds: b.shots.iter().map(|x| u32::from(x.seconds)).sum(),
        shot_count: b.shots.len(),
        checklist_count: b.checklist.len(),
        rights_note: &b.rights_note,
        synthetic_media_review: b.synthetic_media_review,
    }
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
fn timestamp(s: u32) -> String {
    captions::timestamp(u64::from(s) * 1000)
}
fn files(b: &Brief) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut shot_list = format!(
        "# {}\n\nAudience: {}\nGoal: {}\n\nRights review: {}\nSynthetic media review required: {}\n\n",
        b.title, b.audience, b.objective, b.rights_note, b.synthetic_media_review
    );
    let mut vtt = String::from(
        "WEBVTT\n\nNOTE Draft timings derive from the brief. Proofread and align to your final recording.\n\n",
    );
    let mut start = 0;
    for (i, shot) in b.shots.iter().enumerate() {
        let end = start + u32::from(shot.seconds);
        shot_list.push_str(&format!(
            "{}. {} to {}\n   Visual: {}\n   Narration: {}\n\n",
            i + 1,
            timestamp(start),
            timestamp(end),
            shot.visual,
            shot.narration
        ));
        vtt.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            i + 1,
            timestamp(start),
            timestamp(end),
            escape(&shot.narration)
        ));
        start = end;
    }
    let bullets: String = b
        .checklist
        .iter()
        .map(|s| format!("<li>{}</li>", escape(s)))
        .collect();
    let title = escape(&b.title);
    let html = format!(
        r#"<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<title>{title} — companion handout</title>
<style>
@page{{size: auto; margin: 17mm}}
*{{box-sizing:border-box}}
body{{font:1rem/1.5 system-ui,sans-serif;margin:3rem auto;max-width:44rem;padding:0 1.3rem;color:#1a2636;background:white}}
header{{border-top:.42rem solid #176d61;margin-bottom:1.4rem;padding-top:.85rem}}
h1{{font-size:clamp(1.7rem,4vw,2.5rem);line-height:1.15;margin:.25rem 0}}
.eyebrow{{font-weight:750;letter-spacing:.08em;text-transform:uppercase;color:#176d61}}
li{{break-inside:avoid;padding:.4rem .15rem .4rem .3rem}}
footer{{border-top:1px solid #a1aeaa;padding-top:.5rem;margin-top:1.4rem;font-size:.9rem}}
@media print{{body{{margin:0;max-width:none;padding:0}}}}
</style>
<header><p class="eyebrow">Field notes · Profit Nova</p><h1>{title}</h1><p>{audience}</p></header>
<main><h2>What you’ll do</h2><p>{objective}</p><h2>Checklist</h2><ol>{bullets}</ol></main>
<footer>Keep this handout with your project notes.</footer></html>
"#,
        audience = escape(&b.audience),
        objective = escape(&b.objective)
    );
    Ok(BTreeMap::from([
        ("brief.json".to_owned(), format_json(b)?),
        ("plan.json".to_owned(), format_json(&plan(b))?),
        ("shot-list.txt".to_owned(), shot_list.into_bytes()),
        ("captions-draft.vtt".to_owned(), vtt.into_bytes()),
        ("handout.html".to_owned(), html.into_bytes()),
        ("handout.typ".to_owned(), PAPER.as_bytes().to_vec()),
    ]))
}
fn entry(bytes: &[u8]) -> FileEntry {
    FileEntry {
        bytes: bytes.len(),
        sha256: format!("{:x}", Sha256::digest(bytes)),
    }
}
fn write_new(path: &Path, data: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    f.write_all(data)?;
    f.sync_all()?;
    Ok(())
}
fn pdf_ok(data: &[u8]) -> bool {
    data.starts_with(b"%PDF-")
        && data
            .rsplit(|&x| x == b'\n')
            .take(4)
            .any(|line| line.trim_ascii() == b"%%EOF")
}
fn bundle(b: &Brief, output: &Path, typst: Option<&Path>) -> Result<()> {
    // No replace/merge/recursive cleanup on user data. The manifest is the final commit marker.
    let name = output
        .file_name()
        .ok_or("output path needs a new directory name")?;
    let parent = output
        .parent()
        .filter(|x| !x.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = checked(parent)?;
    if !parent.is_dir() {
        return fail("output parent must be a directory");
    }
    let output = parent.join(name);
    let tool = typst.map(checked).transpose()?;
    if tool.as_ref().is_some_and(|p| {
        !p.is_file()
            || !matches!(
                p.file_name().and_then(|name| name.to_str()),
                Some("typst" | "typst.exe")
            )
    }) {
        return fail("Typst path must be a verified executable named typst or typst.exe");
    }
    let generated = files(b)?;
    fs::create_dir(&output)?;
    let mut manifest = Manifest {
        schema_version: 1,
        renderer: "print-html".to_owned(),
        files: BTreeMap::new(),
    };
    for (name, bytes) in &generated {
        write_new(&output.join(name), bytes)?;
        manifest.files.insert(name.clone(), entry(bytes));
    }
    if let Some(path) = tool {
        let path = path.canonicalize()?;
        let status = Command::new(path)
            .args([
                "compile",
                "--root",
                ".",
                "--creation-timestamp",
                "0",
                "--ignore-system-fonts",
                "handout.typ",
                PDF,
            ])
            .current_dir(&output)
            .stdin(Stdio::null())
            .status()?;
        if !status.success() {
            return fail("Typst failed; output has no completion manifest");
        }
        let bytes = read_limited(&output.join(PDF), MAX_OUTPUT)?;
        if !pdf_ok(&bytes) {
            return fail("Typst output failed basic PDF format validation");
        }
        manifest.files.insert(PDF.to_owned(), entry(&bytes));
        manifest.renderer = "typst".to_owned();
    }
    write_new(&output.join(MANIFEST), &format_json(&manifest)?)?;
    Ok(())
}
fn verify(output: &Path) -> Result<()> {
    let root = checked(output)?;
    if !root.is_dir() {
        return fail("verify requires a bundle directory");
    }
    let manifest: Manifest =
        serde_json::from_slice(&read_limited(&root.join(MANIFEST), MAX_BRIEF)?)?;
    if manifest.schema_version != 1 || !matches!(manifest.renderer.as_str(), "typst" | "print-html")
    {
        return fail("unsupported bundle schema or renderer");
    }
    let brief = parse_brief(&read_limited(&root.join("brief.json"), MAX_BRIEF)?)?;
    let expected = files(&brief)?;
    if manifest.files.len() != expected.len() + usize::from(manifest.renderer == "typst")
        || fs::read_dir(&root)?.take(expected.len() + 3).count() != manifest.files.len() + 1
    {
        return fail("unexpected or missing bundle files");
    }
    for (name, value) in &expected {
        let data = read_limited(&root.join(name), MAX_OUTPUT)?;
        if &data != value || manifest.files.get(name) != Some(&entry(&data)) {
            return fail(&format!("bundle verification failed for {name}"));
        }
    }
    if manifest.renderer == "typst" {
        let data = read_limited(&root.join(PDF), MAX_OUTPUT)?;
        if !pdf_ok(&data) || manifest.files.get(PDF) != Some(&entry(&data)) {
            return fail("bundle verification failed for PDF");
        }
    }
    Ok(())
}
fn run() -> Result<()> {
    use std::{ffi::OsStr, io::Write};
    let a: Vec<_> = env::args_os().skip(1).collect();
    let usage = "profit-nova plan BRIEF.json | bundle BRIEF.json NEW_DIRECTORY [--typst EXECUTABLE] | verify DIRECTORY | review-campaign PACKET.json | inspect-clip-source SOURCE.mp4 WORKSPACE --ffprobe EXECUTABLE | render-clip RIGHTS.json SOURCE.mp4 NEW.mp4 --ffmpeg EXECUTABLE --ffprobe EXECUTABLE | export-captions RIGHTS.json RENDER.json CLIP.mp4 TRANSCRIPT.json NEW.vtt --approved-transcript-sha256 HASH | prepare-clip-handoff RIGHTS.json RENDER.json CLIP.mp4 CAPTIONS.json CAPTIONS.vtt REVIEW.json NEW.json --review-sha256 HASH | rank-clip-candidates RIGHTS.json SOURCE.mp4 NEW.json --window-ms MS --ffmpeg EXECUTABLE --ffprobe EXECUTABLE | plan-clip-batch RIGHTS.json SOURCE.mp4 CANDIDATES.json SELECTION.json NEW.json --selection-sha256 HASH | run-planned-clip RIGHTS.json SOURCE.mp4 PLAN.json WORKSPACE --job-id ID --plan-sha256 HASH --ffmpeg EXECUTABLE --ffprobe EXECUTABLE | inspect-clip-batch RIGHTS.json SOURCE.mp4 PLAN.json WORKSPACE --plan-sha256 HASH [--html | --preview-html review-NAME.html]";
    match a.as_slice() {
        [verb] if verb == "--help" || verb == "-h" => println!("{usage}"),
        [verb, b] if verb == "plan" => {
            let b = parse_brief(&read_limited(Path::new(b), MAX_BRIEF)?)?;
            std::io::stdout().write_all(&format_json(&plan(&b))?)?;
        }
        [verb, b, o] | [verb, b, o, _, _] if verb == "bundle" => {
            let tool = if let [_, _, _, option, tool] = a.as_slice() {
                if option != OsStr::new("--typst") {
                    return fail(usage);
                }
                Some(Path::new(tool))
            } else {
                None
            };
            let b = parse_brief(&read_limited(Path::new(b), MAX_BRIEF)?)?;
            bundle(&b, Path::new(o), tool)?;
            println!("Bundle complete");
        }
        [verb, source, workspace, flag, ffprobe]
            if verb == "inspect-clip-source" && flag == "--ffprobe" =>
        {
            let receipt = clip::inspect_source_profile(
                Path::new(source),
                Path::new(workspace),
                Path::new(ffprobe),
            )?;
            std::io::stdout().write_all(&format_json(&receipt)?)?;
        }
        [verb, b] if verb == "review-campaign" => {
            let data = read_limited(Path::new(b), MAX_BRIEF)
                .map_err(|_| "campaign packet must be a bounded local regular file")?;
            let packet = serde_json::from_slice(&data)
                .map_err(|_| "invalid campaign packet JSON or schema")?;
            std::io::stdout().write_all(&format_json(&campaign::review(&packet))?)?;
        }
        [
            verb,
            packet,
            source,
            output,
            ffmpeg_arg,
            ffmpeg,
            ffprobe_arg,
            ffprobe,
        ] if verb == "render-clip" && ffmpeg_arg == "--ffmpeg" && ffprobe_arg == "--ffprobe" => {
            let receipt = clip::run(
                Path::new(packet),
                Path::new(source),
                Path::new(output),
                Path::new(ffmpeg),
                Path::new(ffprobe),
            )?;
            std::io::stdout().write_all(&format_json(&receipt)?)?;
        }
        [
            verb,
            rights,
            render,
            media,
            transcript,
            output,
            option,
            digest,
        ] if verb == "export-captions" && option == "--approved-transcript-sha256" => {
            let receipt = captions::run(
                Path::new(rights),
                Path::new(render),
                Path::new(media),
                Path::new(transcript),
                Path::new(output),
                digest
                    .to_str()
                    .ok_or("approved transcript SHA-256 must be lowercase hexadecimal")?,
            )?;
            std::io::stdout().write_all(&format_json(&receipt)?)?;
        }
        [
            verb,
            rights,
            render,
            media,
            caption_receipt,
            sidecar,
            review,
            output,
            flag,
            digest,
        ] if verb == "prepare-clip-handoff" && flag == "--review-sha256" => {
            let receipt = handoff::run(
                [
                    Path::new(rights),
                    Path::new(render),
                    Path::new(media),
                    Path::new(caption_receipt),
                    Path::new(sidecar),
                    Path::new(review),
                    Path::new(output),
                ],
                digest
                    .to_str()
                    .ok_or("review SHA-256 must be lowercase hexadecimal")?,
            )?;
            std::io::stdout().write_all(&format_json(&receipt)?)?;
        }
        [
            verb,
            rights,
            source,
            output,
            window_arg,
            window,
            ffmpeg_arg,
            ffmpeg,
            ffprobe_arg,
            ffprobe,
        ] if verb == "rank-clip-candidates"
            && window_arg == "--window-ms"
            && ffmpeg_arg == "--ffmpeg"
            && ffprobe_arg == "--ffprobe" =>
        {
            let window = window
                .to_str()
                .and_then(|value| {
                    (!value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()))
                        .then(|| value.parse::<u64>().ok())
                        .flatten()
                })
                .ok_or("candidate window must be whole milliseconds")?;
            let receipt = candidates::run(
                Path::new(rights),
                Path::new(source),
                Path::new(output),
                Path::new(ffmpeg),
                Path::new(ffprobe),
                window,
            )?;
            std::io::stdout().write_all(&format_json(&receipt)?)?;
        }
        [
            verb,
            rights,
            source,
            report,
            selection,
            output,
            flag,
            digest,
        ] if verb == "plan-clip-batch" && flag == "--selection-sha256" => {
            let receipt = batch::run(
                Path::new(rights),
                Path::new(source),
                Path::new(report),
                Path::new(selection),
                Path::new(output),
                digest
                    .to_str()
                    .ok_or("selection SHA-256 must be lowercase hexadecimal")?,
            )?;
            std::io::stdout().write_all(&format_json(&receipt)?)?;
        }
        [
            verb,
            rights,
            source,
            plan,
            workspace,
            job_flag,
            job_id,
            plan_flag,
            plan_hash,
            ffmpeg_flag,
            ffmpeg,
            ffprobe_flag,
            ffprobe,
        ] if verb == "run-planned-clip"
            && job_flag == "--job-id"
            && plan_flag == "--plan-sha256"
            && ffmpeg_flag == "--ffmpeg"
            && ffprobe_flag == "--ffprobe" =>
        {
            let receipt = execute::run(
                [
                    Path::new(rights),
                    Path::new(source),
                    Path::new(plan),
                    Path::new(workspace),
                    Path::new(ffmpeg),
                    Path::new(ffprobe),
                ],
                job_id
                    .to_str()
                    .ok_or("job ID must be lowercase hexadecimal")?,
                plan_hash
                    .to_str()
                    .ok_or("plan SHA-256 must be lowercase hexadecimal")?,
            )?;
            std::io::stdout().write_all(&format_json(&receipt)?)?;
        }
        [
            verb,
            rights,
            source,
            plan,
            workspace,
            flag,
            plan_hash,
            extra @ ..,
        ] if verb == "inspect-clip-batch"
            && flag == "--plan-sha256"
            && (extra.is_empty()
                || extra == ["--html"]
                || matches!(extra, [mode, _] if mode == "--preview-html")) =>
        {
            let paths = [
                Path::new(rights),
                Path::new(source),
                Path::new(plan),
                Path::new(workspace),
            ];
            let hash = plan_hash
                .to_str()
                .ok_or("plan SHA-256 must be lowercase hexadecimal")?;
            if let [_, leaf] = extra {
                let leaf = leaf.to_str().ok_or("preview filename must be ASCII")?;
                let receipt = execute::write_preview(paths, hash, leaf)?;
                std::io::stdout().write_all(&format_json(&receipt)?)?;
            } else {
                let status = execute::inspect(paths, hash)?;
                if extra.is_empty() {
                    std::io::stdout().write_all(&format_json(&status)?)?;
                } else {
                    std::io::stdout().write_all(status.review_html()?.as_bytes())?;
                }
            }
        }
        [verb, o] if verb == "verify" => {
            verify(Path::new(o))?;
            println!("Bundle verified");
        }
        _ => return fail(usage),
    }
    Ok(())
}
fn main() {
    if let Err(err) = run() {
        eprintln!("profit-nova: {err}");
        std::process::exit(1);
    }
}
