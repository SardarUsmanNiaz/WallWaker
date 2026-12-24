# Builds the installer: target\release\bundle\nsis\*-setup.exe
$ErrorActionPreference = 'Stop'
Push-Location "$PSScriptRoot\.."
try {
  cargo build --release --locked -p lw-engine
  if ($LASTEXITCODE) { throw 'The engine did not build.' }
  Set-Location crates\app
  npx --yes '@tauri-apps/cli@2' build --config tauri.package.json
  if ($LASTEXITCODE) { throw 'The installer did not build.' }
} finally { Pop-Location }
