# Hosted Windows QA only. No install, PATH edits, provider login, or binary in source.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Copy-PinnedFfmpegTools {
    param([string]$ZipPath, [string]$Destination)

    # Use an exact entry allowlist and fixed output leaves, not an archive-wide extract.
    $expected = [ordered]@{ 'ffmpeg.exe' = 110590976; 'ffprobe.exe' = 110374912 }
    $archive = [IO.Compression.ZipFile]::OpenRead($ZipPath)
    try {
        foreach ($name in $expected.Keys) {
            $entryPath = "ffmpeg-9.1-essentials_build/bin/$name"
            $entries = @($archive.Entries | Where-Object { $_.FullName -ceq $entryPath })
            if ($entries.Count -ne 1 -or $entries[0].Length -ne $expected[$name]) {
                throw "Pinned FFmpeg ZIP is missing its exact reviewed $name entry."
            }
            [IO.Compression.ZipFileExtensions]::ExtractToFile(
                $entries[0], (Join-Path $Destination $name), $false
            )
        }
    }
    finally {
        $archive.Dispose()
    }
}

if (-not $IsWindows -or -not $env:RUNNER_TEMP) {
    throw 'This check requires a GitHub Actions Windows runner.'
}

# D: can be ReFS on hosted runners. Keep ADS and atomic hard-link fixtures
# on a confirmed NTFS volume, falling back to the Windows runner user temp.
# https://github.com/actions/runner-images/issues/15315
$profile = [Environment]::GetFolderPath('LocalApplicationData')
$profileTemp = if ($profile) { Join-Path $profile 'Temp' }
$base = $null
foreach ($candidate in @($env:RUNNER_TEMP, [IO.Path]::GetTempPath(), $profileTemp)) {
    if ($candidate -and (Test-Path -LiteralPath $candidate -PathType Container)) {
        $path = (Get-Item -LiteralPath $candidate).FullName
        if ([IO.DriveInfo]::new([IO.Path]::GetPathRoot($path)).DriveFormat -eq 'NTFS') {
            $base = $path
            break
        }
    }
}
if (-not $base) {
    throw 'No NTFS runner temp directory is available for the ADS and hard-link tests.'
}

$scratch = Join-Path $base ("profit-nova-media-" + [Guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($scratch) | Out-Null
try {
    # FFmpeg.org links to Gyan's Windows builds. This 9.1 asset and SHA were
    # verified against the release asset and Gyan's matching published digest.
    # No mutable aliases or checksum downloads at runtime.
    $url = 'https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.zip'
    $sha256 = 'b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd'
    $bytes = 119467219
    $zip = Join-Path $scratch 'ffmpeg-9.1.zip'
    & curl.exe --proto '=https' --proto-redir '=https' --max-time 120 --max-redirs 5 --max-filesize $bytes `
        --fail --silent --show-error --location --output $zip $url
    if ($LASTEXITCODE -ne 0) { throw 'Pinned FFmpeg ZIP download failed.' }
    if ((Get-Item -LiteralPath $zip).Length -ne $bytes -or
        (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant() -cne $sha256) {
        throw 'Pinned FFmpeg ZIP failed size or SHA-256 verification.'
    }
    Copy-PinnedFfmpegTools -ZipPath $zip -Destination $scratch

    $env:TMP = $scratch
    $env:TEMP = $scratch
    $env:PROFIT_NOVA_FFMPEG = Join-Path $scratch 'ffmpeg.exe'
    $env:PROFIT_NOVA_FFPROBE = Join-Path $scratch 'ffprobe.exe'
    & $env:PROFIT_NOVA_FFMPEG -version
    if ($LASTEXITCODE -ne 0) { throw 'Pinned FFmpeg did not start.' }
    & $env:PROFIT_NOVA_FFPROBE -version
    if ($LASTEXITCODE -ne 0) { throw 'Pinned FFprobe did not start.' }
    & cargo test --locked -- --nocapture
    if ($LASTEXITCODE -ne 0) { throw 'Windows CLI and media validation failed.' }
    $env:CARGO_INCREMENTAL = '0'
    & cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'Windows release build failed.' }
    $candidate = Join-Path $env:RUNNER_TEMP 'profit-nova-portable'
    [IO.Directory]::CreateDirectory($candidate) | Out-Null
    & python ./scripts/package_portable.py --target windows-x86_64 --binary ./target/release/profit-nova.exe `
        --output (Join-Path $candidate 'Profit-Nova-Windows-x86_64.zip') `
        --ffmpeg $env:PROFIT_NOVA_FFMPEG --ffprobe $env:PROFIT_NOVA_FFPROBE
    if ($LASTEXITCODE -ne 0) { throw 'Extracted Windows portable demo failed.' }

}
finally {
    Remove-Item -LiteralPath $scratch -Recurse -Force
}
