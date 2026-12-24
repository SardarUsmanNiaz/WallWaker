<#
  .SYNOPSIS
    Measures the engine in each state. Takes about a minute and covers your wallpaper meanwhile.
  .EXAMPLE
    bench\run.ps1 -Engine target\release\lw-engine.exe -Data C:\some\library-folder
  .NOTES
    Uses its own settings and command pipe, so an engine you already use is left alone.
    LW_BENCH makes the engine draw even when windows cover the desktop. Without it, a
    covered desktop would measure as asleep.
#>
param([Parameter(Mandatory)][string]$Engine, [Parameter(Mandatory)][string]$Data,
  [string[]]$Wallpapers = @('moonlit-lake', 'golden-valley', 'scene-aurora', 'scene-deepfield'), [int]$Seconds = 7)
$ErrorActionPreference = 'Stop'
$env:LW_DATA_DIR = (Resolve-Path $Data).Path; $env:LW_PIPE_SUFFIX = '-bench'; $env:LW_BENCH = '1'
$exe = (Resolve-Path $Engine).Path
$proc = Start-Process $exe -ArgumentList run -PassThru
try {
  Start-Sleep 1
  foreach ($w in $Wallpapers) {
    & $exe apply $w | Out-Null; Start-Sleep 2
    & "$PSScriptRoot\measure.ps1" -Id $proc.Id -Seconds $Seconds -Label $w -Json
  }
  & $exe pause | Out-Null; Start-Sleep 10
  & "$PSScriptRoot\measure.ps1" -Id $proc.Id -Seconds $Seconds -Label 'asleep' -Json
} finally { & $exe quit | Out-Null; if (-not $proc.WaitForExit(4000)) { Stop-Process -Id $proc.Id } }
