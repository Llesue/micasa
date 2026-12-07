# Build the Micasa MSI with WiX 3.14 on Windows.
#
#   .\scripts\build-msi.ps1
#   .\scripts\build-msi.ps1 -WixDir C:\path\to\wix314
#
# Requires: dist\micasa.exe, WiX 3.14 (candle.exe, light.exe,
# WixUIExtension.dll, WixUtilExtension.dll).

param(
    [string]$WixDir = $env:WIX,
    [string]$Version = ""
)

$ErrorActionPreference = "Stop"

$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
Set-Location $root

if (-not $WixDir) {
    $WixDir = Join-Path $env:USERPROFILE "wix314"
}

$candle = Join-Path $WixDir "candle.exe"
$light = Join-Path $WixDir "light.exe"
$uiExt = Join-Path $WixDir "WixUIExtension.dll"
$utilExt = Join-Path $WixDir "WixUtilExtension.dll"
foreach ($tool in @($candle, $light, $uiExt, $utilExt)) {
    if (-not (Test-Path $tool)) {
        throw "WiX tool not found: $tool (use -WixDir or set WIX)"
    }
}

if (-not $Version) {
    $versionLine = Select-String -Path "Cargo.toml" -Pattern '^version\s*=\s*"(.+)"' | Select-Object -First 1
    if (-not $versionLine) {
        throw "cannot read version from Cargo.toml"
    }
    $version = $versionLine.Matches[0].Groups[1].Value
} else {
    $version = $Version
}
# MSI ProductVersion must be numeric; keep the pre-release label in the file name.
$fullVersion = $version
$version = $version.Split('-')[0]

$app = Join-Path $root "dist\micasa.exe"
if (-not (Test-Path $app)) {
    throw "dist\micasa.exe not found; build the app first"
}

$docs = @{
    AppIcon = Join-Path $root "installer\micasa-setup.ico"
    LicenseRtf = Join-Path $root "installer\LICENSE.rtf"
    DialogBmp = Join-Path $root "installer\wix-dialog.bmp"
    BannerBmp = Join-Path $root "installer\wix-banner.bmp"
    Readme = Join-Path $root "README.md"
    ReadmeEn = Join-Path $root "README.en.md"
    LicenseTxt = Join-Path $root "LICENSE"
    Notices = Join-Path $root "THIRD_PARTY_NOTICES.md"
    ReleaseNotes = Join-Path $root "RELEASE_NOTES.md"
    Screenshot = Join-Path $root "assets\screenshot.jpg"
    Logo = Join-Path $root "assets\micasa-logo.svg"
}
foreach ($doc in $docs.GetEnumerator()) {
    if (-not (Test-Path $doc.Value)) {
        throw "$($doc.Key) not found: $($doc.Value)"
    }
}

$objDir = Join-Path $root "dist\msi-obj"
if (Test-Path $objDir) {
    Remove-Item $objDir -Recurse -Force
}
New-Item -ItemType Directory -Path $objDir | Out-Null

$out = Join-Path $root "dist\Micasa-$fullVersion-x64.msi"
if (Test-Path $out) {
    Remove-Item $out -Force
}

$candleArgs = @(
    "-nologo",
    "-arch", "x64",
    "-ext", $uiExt,
    "-ext", $utilExt,
    "-dAppVersion=$version",
    "-dAppExe=$app",
    "-dAppIcon=$($docs.AppIcon)",
    "-dLicenseRtf=$($docs.LicenseRtf)",
    "-dDialogBmp=$($docs.DialogBmp)",
    "-dBannerBmp=$($docs.BannerBmp)",
    "-dReadme=$($docs.Readme)",
    "-dReadmeEn=$($docs.ReadmeEn)",
    "-dLicenseTxt=$($docs.LicenseTxt)",
    "-dNotices=$($docs.Notices)",
    "-dReleaseNotes=$($docs.ReleaseNotes)",
    "-dScreenshot=$($docs.Screenshot)",
    "-dLogo=$($docs.Logo)",
    "-out", (Join-Path $objDir "micasa.wixobj"),
    (Join-Path $root "installer\micasa.wxs")
)

Write-Host "==> candle $version"
& $candle @candleArgs
if ($LASTEXITCODE -ne 0) {
    throw "candle failed with exit code $LASTEXITCODE"
}

$lightArgs = @(
    "-nologo",
    "-ext", $uiExt,
    "-ext", $utilExt,
    "-cultures:en-us",
    # Per-machine MSI: ProgramMenuFolder/DesktopFolder resolve to the
    # all-users folders when ALLUSERS=1; ICE38/43/57 are false positives here.
    "-sice:ICE38",
    "-sice:ICE43",
    "-sice:ICE57",
    "-out", $out,
    (Join-Path $objDir "micasa.wixobj")
)

Write-Host "==> light"
& $light @lightArgs
if ($LASTEXITCODE -ne 0) {
    throw "light failed with exit code $LASTEXITCODE"
}

Get-Item $out | Select-Object FullName, Length
Get-FileHash $out -Algorithm SHA256 | Select-Object Hash
