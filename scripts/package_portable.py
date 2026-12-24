"""Build a deterministic unsigned package from one reviewed release binary."""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import re
import stat
import struct
import subprocess
import sys
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
MAX_BINARY_BYTES = 16 * 1024 * 1024
TARGETS = {"windows-x86_64": ("profit-nova.exe", "x86_64-pc-windows-msvc"),
           "linux-x86_64": ("profit-nova", "x86_64-unknown-linux-gnu")}


def require(test, message):
    if not test:
        raise RuntimeError(message)


def command(*argv):
    return subprocess.check_output(argv, cwd=ROOT, text=True, timeout=120).strip()


def sha(data):
    return hashlib.sha256(data).hexdigest()


def validate_binary(data, target):
    """Bounded structural preflight; only an extracted smoke proves execution."""
    if target == "linux-x86_64":
        # ELF64 little-endian, x86-64, current version, executable or PIE.
        if len(data) < 64 or data[:7] != b"\x7fELF\x02\x01\x01":
            return False
        kind, machine, version, entry, phoff = struct.unpack_from("<HHIQQ", data, 16)
        ehsize, phentsize, phnum = struct.unpack_from("<HHH", data, 52)
        if (kind not in (2, 3) or machine != 0x3E or version != 1 or not entry
                or ehsize != 64 or phentsize != 56 or not 0 < phnum < 0xFFFF
                or phoff < ehsize or phoff + phentsize * phnum > len(data)):
            return False
        executable_entry = False
        for i in range(phnum):
            ptype, flags, offset, address, _, filesz, memsz, _ = struct.unpack_from(
                "<IIQQQQQQ", data, phoff + i * phentsize)
            if ptype != 1:  # PT_LOAD
                continue
            if filesz > memsz or offset + filesz > len(data):
                return False
            if flags & 1 and address <= entry < address + filesz:
                executable_entry = True
        return executable_entry

    if target != "windows-x86_64" or len(data) < 64 or data[:2] != b"MZ":
        return False
    offset = int.from_bytes(data[60:64], "little")
    if offset < 64 or offset + 24 > len(data) or data[offset:offset + 4] != b"PE\0\0":
        return False
    machine, sections, _, _, _, optional_size, flags = struct.unpack_from("<HHIIIHH", data, offset + 4)
    # Executable image, not DLL; PE32+ fixed optional header and section table.
    if machine != 0x8664 or not 0 < sections <= 96 or not flags & 0x0002 or flags & 0x2000:
        return False
    optional = offset + 24
    table = optional + optional_size
    if optional_size < 112 or table + sections * 40 > len(data):
        return False
    magic = struct.unpack_from("<H", data, optional)[0]
    entry = struct.unpack_from("<I", data, optional + 16)[0]
    directories = struct.unpack_from("<I", data, optional + 108)[0]
    if magic != 0x20B or not entry or 112 + directories * 8 > optional_size:
        return False
    executable_entry = False
    for i in range(sections):
        section = table + i * 40
        _, address, raw_size, raw_offset = struct.unpack_from("<IIII", data, section + 8)
        characteristics = struct.unpack_from("<I", data, section + 36)[0]
        if raw_size and (raw_offset < table + sections * 40 or raw_offset + raw_size > len(data)):
            return False
        if characteristics & 0x20000000 and address <= entry < address + raw_size:
            executable_entry = True
    return executable_entry

def notices(target):
    registry = json.loads(command("cargo", "metadata", "--format-version", "1",
                                  "--locked", "--offline", "--filter-platform", target))
    files = {}
    index = {}
    for package in registry["packages"]:
        if package["source"] is None:
            continue  # The project itself is not relicensed by this builder.
        require(package["source"].startswith("registry+"), "Only noticed registry dependencies are supported")
        crate = f'{package["name"]}-{package["version"]}'
        folder = Path(package["manifest_path"]).parent
        paths = sorted(p for p in folder.iterdir() if p.is_file()
                       and p.name.upper().startswith(("LICENSE", "COPYING", "NOTICE")))
        require(paths and package["license"], f"Missing dependency notices for {crate}")
        index[crate] = dict(license=package["license"], files=[p.name for p in paths])
        for path in paths:
            files[f"notices/crates/{crate}/{path.name}"] = path.read_bytes()
    files["notices/registry.json"] = (json.dumps(index, indent=2, sort_keys=True) + "\n").encode()
    rust = Path(command("rustc", "--print", "sysroot")) / "share/doc/rust"
    files["notices/rust/COPYRIGHT-library.html"] = (rust / "COPYRIGHT-library.html").read_bytes()
    rust_licenses = sorted((rust / "licenses").glob("*.txt"))
    require(rust_licenses, "Install Rust license documentation for packaging")
    for path in rust_licenses:
        files[f"notices/rust/licenses/{path.name}"] = path.read_bytes()
    return files


def read_binary(binary, target):
    with binary.open("rb") as stream:
        core = stream.read(MAX_BINARY_BYTES + 1)
    require(0 < len(core) <= MAX_BINARY_BYTES and validate_binary(core, target),
            "The release binary is missing or does not match its target executable structure")
    return core


def build(binary, target, revision, source_dirty):
    name, platform = TARGETS[target]
    core = read_binary(binary, target)
    files = dict(notices(platform))
    files.update({
        name: core,
        "QUICKSTART.md": (ROOT / "demo/QUICKSTART.md").read_bytes(),
        "demo/clip_studio_demo.py": (ROOT / "demo/clip_studio_demo.py").read_bytes(),
        "docs/Creator-Studio-CLI.md": (ROOT / "wiki/Creator-Studio-CLI.md").read_bytes(),
        "brief-v1.schema.json": (ROOT / "brief-v1.schema.json").read_bytes(),
        "examples/backup-restore-spot-check.json": (ROOT / "examples/backup-restore-spot-check.json").read_bytes(),
        "examples/clip-campaign-review.json": (ROOT / "examples/clip-campaign-review.json").read_bytes(),
        "Cargo.lock": (ROOT / "Cargo.lock").read_bytes(),
    })
    manifest = dict(schemaVersion=1, status="unsigned-portable-candidate", target=target,
                    sourceRevision=revision, workingTreeDirty=source_dirty, rustc=command("rustc", "--version"),
                    ffmpegBundled=False, files={
                        leaf: dict(bytes=len(contents), sha256=sha(contents))
                        for leaf, contents in files.items()
                    })
    files["manifest.json"] = (json.dumps(manifest, indent=2, sort_keys=True) + "\n").encode()
    stream = io.BytesIO()
    with zipfile.ZipFile(stream, "w", compression=zipfile.ZIP_STORED, strict_timestamps=True) as archive:
        for leaf, body in sorted(files.items()):
            entry = zipfile.ZipInfo(leaf, date_time=(1980, 1, 1, 0, 0, 0))
            entry.create_system = 3
            mode = 0o755 if leaf == name and target.startswith("linux-") else 0o644
            entry.external_attr = (stat.S_IFREG | mode) << 16
            archive.writestr(entry, body)
    return stream.getvalue(), files, name


def smoke(data, expected, name, ffmpeg, ffprobe):
    # Never expand a third-party archive. Validate our exact generated entry set
    # and bytes before performing the first-run check with the extracted client.
    with tempfile.TemporaryDirectory(prefix="profit-nova-extracted-") as scratch:
        workspace = Path(scratch)
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            require(archive.namelist() == sorted(expected), "Package contains unexpected entries")
            for entry in archive.infolist():
                body = archive.read(entry)
                require(body == expected[entry.filename], f"Package bytes changed for {entry.filename}")
                leaf = workspace / entry.filename
                leaf.parent.mkdir(parents=True, exist_ok=True)
                leaf.write_bytes(body)
                if os.name != "nt":
                    leaf.chmod(entry.external_attr >> 16 & 0o777)
        env = {key: value for key, value in os.environ.items() if key.upper() not in {"PATH", "RUSTUP_HOME", "CARGO_HOME"}}
        env["PATH"] = ""
        binary = workspace / name
        help_text = subprocess.check_output([str(binary), "--help"], cwd=workspace, env=env, timeout=20)
        require(b"run-planned-clip" in help_text, "Extracted binary lacks Clip Studio")
        subprocess.run(
            [sys.executable, str(workspace / "demo/clip_studio_demo.py"),
             "--profit-nova", str(binary), "--ffmpeg", str(ffmpeg), "--ffprobe", str(ffprobe),
             "--workspace", str(workspace / "demo-output")],
            cwd=workspace, env=env, timeout=300, check=True,
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--target", choices=TARGETS, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--ffmpeg", type=Path)
    parser.add_argument("--ffprobe", type=Path)
    args = parser.parse_args()
    require(args.output.suffix == ".zip" and args.output.parent.is_dir(),
            "Use a new .zip file in an existing directory")
    checksum = args.output.with_suffix(".zip.sha256")
    require(not args.output.exists() and not checksum.exists(), "Use fresh candidate and checksum paths")
    require((args.ffmpeg is None) == (args.ffprobe is None), "Pass both local tools for an extracted demo")
    revision = command("git", "rev-parse", "HEAD")
    require(re.fullmatch(r"[0-9a-f]{40}", revision), "Source checkout lacks an exact Git revision")
    source_dirty = bool(command("git", "status", "--porcelain=v1", "--untracked-files=normal"))
    data, expected, name = build(args.binary, args.target, revision, source_dirty)
    if args.ffmpeg is not None:
        smoke(data, expected, name, args.ffmpeg.resolve(strict=True), args.ffprobe.resolve(strict=True))
    # No overwriting an existing package or sidecar. They are not uploaded or
    # exposed by this script. CI may keep them expressly as unsigned artifacts.
    with args.output.open("xb") as stream:
        stream.write(data)
    with checksum.open("x", encoding="ascii", newline="\n") as stream:
        stream.write(f"{sha(data)}  {args.output.name}\n")
    print(f"Built {args.target} unsigned portable candidate from {revision}: {sha(data)}")


if __name__ == "__main__":
    main()
