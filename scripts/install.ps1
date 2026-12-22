# Runs the installer from the last release build. It installs for the whole
# PC, so Windows asks for administrator rights; Window Switcher is closed
# first and started again afterwards.

$ErrorActionPreference = "Stop"

function Fail([string]$Message) {
  [Console]::Error.WriteLine("error: $Message")
  exit 1
}

$repoRoot = Split-Path -Parent $PSScriptRoot
$bundleDir = Join-Path $repoRoot "src-tauri\target\release\bundle\nsis"
$version = (Get-Content -Raw -LiteralPath (Join-Path $repoRoot "src-tauri\tauri.conf.json") | ConvertFrom-Json).version
$setup = Join-Path $bundleDir "Window Switcher_${version}_x64-setup.exe"

if (-not (Test-Path -LiteralPath $setup -PathType Leaf)) {
  Fail "Installer not found: `"$setup`". Run `"npm run release`" first."
}

try {
  # /P: progress only, no questions. /R: start the app when done.
  # Not -Wait: that would also wait for the app the installer starts.
  $process = Start-Process -FilePath $setup -ArgumentList "/P", "/R" -Verb RunAs -PassThru
  $process.WaitForExit()
} catch {
  Fail "The installer did not start. $($_.Exception.Message)"
}
if ($process.ExitCode -ne 0) {
  Fail "The installer failed (exit code $($process.ExitCode))."
}

Write-Output "Installed Window Switcher $version."
