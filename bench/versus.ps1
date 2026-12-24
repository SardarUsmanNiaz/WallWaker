<#
  .SYNOPSIS
    Plays the same video in this engine and in frame-rust, one at a time, and measures both.
  .EXAMPLE
    bench\versus.ps1 -Ours lw-engine.exe -Data library-folder -Wallpaper video-id -Theirs frame-tools.exe -Video clip.mp4 -Order ours,theirs,theirs,ours
  .NOTES
    Needs an NVIDIA card for the power reading. -Covered lets both apps sleep behind a
    maximised window; without it both are told to keep playing. "none" in -Order measures
    the PC with neither running.
#>
param([string]$Ours, [string]$Data, [string]$Wallpaper, [string]$Theirs, [string]$Video,
  [string[]]$Order = @('ours', 'theirs'), [int]$Settle = 6, [int]$Seconds = 7, [switch]$Covered)
$ErrorActionPreference = 'Stop'
$env:LW_DATA_DIR = $Data; $env:LW_PIPE_SUFFIX = '-versus'; $env:LW_BENCH = if ($Covered) { $null } else { '1' }
$log = Join-Path ([IO.Path]::GetTempPath()) 'versus'
foreach ($who in $Order) {
  $p = $null
  if ($who -eq 'ours') {
    $p = Start-Process $Ours -ArgumentList run -PassThru; Start-Sleep 1; & $Ours apply $Wallpaper | Out-Null
  } elseif ($who -eq 'theirs') {
    $a = @('run-wallpaper', "`"$Video`"", '--no-tray', '--seconds', ($Settle + $Seconds + 6)); if (-not $Covered) { $a += '--no-pause' }
    $p = Start-Process $Theirs -ArgumentList $a -PassThru -WindowStyle Hidden -RedirectStandardOutput "$log.out" -RedirectStandardError "$log.err"; Start-Sleep 1
  }
  Start-Sleep $Settle
  # The desktop may be uncovered while we measure, and then ours should wake. Such a run proves nothing.
  $state = { if ($who -eq 'ours') { "$((& $Ours status | ConvertFrom-Json).monitors[0].sleeping)" } }
  $before = & $state
  $smi = Start-Process nvidia-smi -ArgumentList '--query-gpu=power.draw', '--format=csv,noheader,nounits', '-lms', '250' -PassThru -WindowStyle Hidden -RedirectStandardOutput "$log.power"
  $r = if ($p) { & "$PSScriptRoot\measure.ps1" -Id $p.Id -Seconds $Seconds -Label $who -Json | ConvertFrom-Json } else { Start-Sleep $Seconds; [pscustomobject]@{ label = 'none' } }
  Stop-Process -Id $smi.Id
  if ($who -eq 'ours') { $r | Add-Member sleeping "$before -> $(& $state)" }
  $watts = @(Get-Content "$log.power" | Where-Object { $_ -match '^\s*[\d.]+\s*$' } | ForEach-Object { [double]$_ })
  $r | Add-Member gpu_watts ([math]::Round(($watts | Measure-Object -Average).Average, 2))
  if ($who -eq 'ours') { & $Ours quit | Out-Null; if (-not $p.WaitForExit(4000)) { Stop-Process -Id $p.Id } }
  if ($who -eq 'theirs') {
    if (-not $p.WaitForExit(12000)) { Stop-Process -Id $p.Id }
    $r | Add-Member playback ((Select-String -Path "$log.err", "$log.out" -Pattern 'position=\S+ pause=\S+ fps=\S+' -AllMatches | Select-Object -Last 1).Matches.Value)
  }
  $r | ConvertTo-Json -Compress
}
