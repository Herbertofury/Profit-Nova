use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Fixture(PathBuf);
static ID: AtomicUsize = AtomicUsize::new(0);
impl Fixture {
    fn new() -> Self {
        let p = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "profit-nova-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        Fixture(p)
    }
    fn write(&self, name: &str, value: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, value).unwrap();
        path
    }
    fn run(&self, args: &[&OsStr]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_profit-nova"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap()
    }
    fn cli(&self, args: &[&str]) -> Output {
        self.run(&args.iter().map(OsStr::new).collect::<Vec<_>>())
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
const EXAMPLE: &str = include_str!("../examples/backup-restore-spot-check.json");

#[test]
fn derived_bundle_is_deterministic_and_verifiable() {
    let f = Fixture::new();
    f.write("brief.json", EXAMPLE);
    let plan = f.cli(&["plan", "brief.json"]);
    assert!(plan.status.success());
    let value: serde_json::Value = serde_json::from_slice(&plan.stdout).unwrap();
    assert_eq!(value["durationSeconds"], 50);
    assert_eq!(value["shotCount"], 5);
    for folder in ["first", "second"] {
        let bundle = f.cli(&["bundle", "brief.json", folder]);
        assert!(bundle.status.success(), "{:?}", bundle);
        assert!(f.cli(&["verify", folder]).status.success());
    }
    for ent in fs::read_dir(f.0.join("first")).unwrap() {
        let name = ent.unwrap().file_name();
        assert_eq!(
            fs::read(f.0.join("first").join(&name)).unwrap(),
            fs::read(f.0.join("second").join(&name)).unwrap()
        );
    }
    let vtt = fs::read_to_string(f.0.join("first/captions-draft.vtt")).unwrap();
    assert!(vtt.contains("00:00:40.000 --> 00:00:50.000"));
}
#[test]
fn malformed_and_injected_briefs_fail_without_creating_destination() {
    let f = Fixture::new();
    let mut b: serde_json::Value = serde_json::from_str(EXAMPLE).unwrap();
    for (key, value) in [
        ("unknown", serde_json::json!("unexpected")),
        ("title", serde_json::json!("two\nlines")),
        ("schemaVersion", serde_json::json!(2)),
        (
            "shots",
            serde_json::json!([{"seconds": 0,"visual":"x","narration":"y"}]),
        ),
    ] {
        let mut invalid = b.clone();
        invalid[key] = value;
        f.write("invalid.json", serde_json::to_vec(&invalid).unwrap());
        assert!(
            !f.cli(&["bundle", "invalid.json", "new"]).status.success(),
            "{key}"
        );
        assert!(!f.0.join("new").exists());
    }
    b["title"] = serde_json::json!("<script>alert(1)</script>");
    b["shots"][0]["narration"] = serde_json::json!("<b>text</b>");
    f.write("markup.json", serde_json::to_vec(&b).unwrap());
    assert!(f.cli(&["bundle", "markup.json", "safe"]).status.success());
    let html = fs::read_to_string(f.0.join("safe/handout.html")).unwrap();
    assert!(!html.contains("<script>"));
    assert!(html.contains("&lt;script"));
    let vtt = fs::read_to_string(f.0.join("safe/captions-draft.vtt")).unwrap();
    assert!(!vtt.contains("<b>"));
    assert!(vtt.contains("&lt;b&gt;text"));
}
#[test]
fn existing_directories_and_parent_traversal_never_get_written() {
    let f = Fixture::new();
    f.write("brief.json", EXAMPLE);
    fs::create_dir(f.0.join("existing")).unwrap();
    let m = f.write("existing/keep.txt", "never replace");
    assert!(
        !f.cli(&["bundle", "brief.json", "existing"])
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(m).unwrap(), "never replace");
    assert!(
        !f.cli(&["bundle", "brief.json", "existing/../not-created"])
            .status
            .success()
    );
    assert!(!f.0.join("not-created").exists());
}
#[test]
fn tampering_unexpected_files_and_partial_bundles_fail_verification() {
    let f = Fixture::new();
    f.write("brief.json", EXAMPLE);
    assert!(f.cli(&["bundle", "brief.json", "out"]).status.success());
    f.write("out/extra.txt", "extra");
    assert!(!f.cli(&["verify", "out"]).status.success());
    fs::remove_file(f.0.join("out/extra.txt")).unwrap();
    assert!(f.cli(&["verify", "out"]).status.success());
    f.write("out/captions-draft.vtt", "tampered");
    assert!(!f.cli(&["verify", "out"]).status.success());
    fs::remove_file(f.0.join("out/manifest.json")).unwrap();
    assert!(!f.cli(&["verify", "out"]).status.success());
}
#[cfg(unix)]
#[test]
fn follows_no_symlink_in_parent_brief_or_bundle() {
    let f = Fixture::new();
    f.write("brief.json", EXAMPLE);
    fs::create_dir(f.0.join("real")).unwrap();
    std::os::unix::fs::symlink(f.0.join("real"), f.0.join("link")).unwrap();
    assert!(
        !f.cli(&["bundle", "brief.json", "link/out"])
            .status
            .success()
    );
    assert!(!f.0.join("real/out").exists());
    std::os::unix::fs::symlink(f.0.join("brief.json"), f.0.join("aliased.json")).unwrap();
    assert!(!f.cli(&["plan", "aliased.json"]).status.success());
    assert!(f.cli(&["bundle", "brief.json", "out"]).status.success());
    fs::rename(f.0.join("out/shot-list.txt"), f.0.join("unaltered.txt")).unwrap();
    std::os::unix::fs::symlink(f.0.join("unaltered.txt"), f.0.join("out/shot-list.txt")).unwrap();
    assert!(!f.cli(&["verify", "out"]).status.success());
}
#[test]
fn writes_and_verifies_real_pdf_with_explicit_typst() {
    let Some(tool) = std::env::var_os("PROFIT_NOVA_TYPST") else {
        eprintln!(
            "real Typst CLI not configured with PROFIT_NOVA_TYPST; standalone smoke optional"
        );
        return;
    };
    let tool = Path::new(&tool).canonicalize().unwrap();
    let f = Fixture::new();
    f.write("brief.json", EXAMPLE);
    for dir in ["first", "second"] {
        let pdf = f.run(&[
            OsStr::new("bundle"),
            OsStr::new("brief.json"),
            OsStr::new(dir),
            OsStr::new("--typst"),
            tool.as_os_str(),
        ]);
        assert!(pdf.status.success(), "{:?}", pdf);
        assert!(f.cli(&["verify", dir]).status.success());
    }
    let bytes = fs::read(f.0.join("first/handout.pdf")).unwrap();
    assert!(bytes.starts_with(b"%PDF-") && bytes.len() > 1000);
    assert_eq!(bytes, fs::read(f.0.join("second/handout.pdf")).unwrap());
    f.write("first/handout.pdf", "%PDF-fake\n%%EOF\n");
    assert!(!f.cli(&["verify", "first"]).status.success());
}

#[test]
fn bundle_manifest_refuses_duplicate_decoded_filenames_without_writes() {
    let f = Fixture::new();
    f.write("brief.json", EXAMPLE);
    assert!(f.cli(&["bundle", "brief.json", "unique"]).status.success());
    assert!(f.cli(&["verify", "unique"]).status.success());
    let root = f.0.join("unique");
    let manifest_path = root.join("manifest.json");
    let original = fs::read_to_string(&manifest_path).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&original).unwrap();
    let files = parsed["files"].as_object().unwrap();
    let exact = files["shot-list.txt"].clone();
    let wrong = serde_json::json!({"bytes": 0, "sha256": "0".repeat(64)});
    let snapshot: Vec<_> = fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path != &manifest_path)
        .map(|path| {
            let bytes = fs::read(&path).unwrap();
            (path, bytes)
        })
        .collect();
    for (key, value) in [
        (r#""shot-list.txt""#, wrong.clone()),
        (r#""shot-list.txt""#, exact.clone()),
        (r#""shot-list\u002etxt""#, wrong),
        (r#""shot-list\u002etxt""#, exact),
    ] {
        // The valid original entry remains last; a last-wins map hides the duplicate.
        let altered = original.replacen(
            r#""files": {"#,
            &format!(r#""files": {{{key}: {value},"#),
            1,
        );
        assert_ne!(altered, original);
        fs::write(&manifest_path, &altered).unwrap();
        let rejected = f.cli(&["verify", "unique"]);
        assert!(!rejected.status.success(), "{key}");
        assert!(
            String::from_utf8_lossy(&rejected.stderr)
                .contains("duplicate bundle manifest filename")
        );
        assert_eq!(fs::read_to_string(&manifest_path).unwrap(), altered);
        for (path, bytes) in &snapshot {
            assert_eq!(&fs::read(path).unwrap(), bytes);
        }
    }
    // A unique map may have any order; bytes of the generated bundle are still valid.
    let reversed = files
        .iter()
        .rev()
        .map(|(name, entry)| format!("{}: {entry}", serde_json::to_string(name).unwrap()))
        .collect::<Vec<_>>()
        .join(",");
    let reordered = format!(
        r#"{{"renderer":"print-html","files":{{{reversed}}},"schemaVersion":1}}"#
    );
    fs::write(&manifest_path, &reordered).unwrap();
    assert!(f.cli(&["verify", "unique"]).status.success());
    assert_eq!(fs::read_to_string(&manifest_path).unwrap(), reordered);
    fs::write(&manifest_path, &original).unwrap();
    assert!(f.cli(&["verify", "unique"]).status.success());
    assert_eq!(fs::read_to_string(&manifest_path).unwrap(), original);
}
