param(
    [string]$Target = "",
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

$Version = (Select-String -Path (Join-Path $Root "Cargo.toml") -Pattern '^version = "([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value

if (-not $Target) {
    $Target = (& rustc -vV | Select-String '^host:' | ForEach-Object { ($_ -split ':')[1].Trim() })
}

if (-not $SkipBuild) {
    cargo build --release --target $Target --bin portview
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
}

$SrcExe = Join-Path $Root "target\$Target\release\portview.exe"
if (-not (Test-Path $SrcExe)) { throw "Release binary not found: $SrcExe" }

$OutDir = Join-Path $Root "target\release\bundle"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$ArchTag = if ($Target.StartsWith("aarch64")) { "arm64" } else { "x64" }

$Makensis = $null
$cmd = Get-Command makensis.exe -ErrorAction SilentlyContinue
if ($cmd) { $Makensis = $cmd.Source }
if (-not $Makensis) {
    foreach ($candidate in @("C:\Program Files (x86)\NSIS\makensis.exe", "C:\Program Files\NSIS\makensis.exe")) {
        if (Test-Path $candidate) { $Makensis = $candidate; break }
    }
}
if (-not $Makensis) { throw "makensis not found. Install NSIS (e.g. choco install nsis -y)." }

$ScriptPath = Join-Path $Root "packaging\windows\installer.nsi"
$IconPath = Join-Path $Root "assets\icon.ico"
& $Makensis "/DSRC_EXE=$SrcExe" "/DOUT_DIR=$OutDir" "/DICON_PATH=$IconPath" "/DARCH_TAG=$ArchTag" "/DVERSION=$Version" $ScriptPath
if ($LASTEXITCODE -ne 0) { throw "makensis failed with exit code $LASTEXITCODE" }

Write-Host "Built NSIS installer in $OutDir"
