<#
.SYNOPSIS
  Measures what a wallpaper app really costs, the same way for every app.
.EXAMPLE
  bench\measure.ps1 -Process lw-engine -Seconds 10 -Label "rain, running"
  bench\measure.ps1 -Process wallpaper64,wallpaper32 -Label "Wallpaper Engine"
.NOTES
  CPU is a share of the whole processor, as in Task Manager. GPU is the busiest engine
  type, summed over the processes. DWM is reported too, because the desktop compositor
  does part of the work for every wallpaper app and hiding that would be unfair.
  Compare apps on the same PC with the same wallpaper, resolution, frame rate and power plan.
#>
param([string[]]$Process, [int[]]$Id, [int]$Seconds = 10, [string]$Label = '', [switch]$Json)
$ErrorActionPreference = 'Stop'
$targets = @(if ($Id) { Get-Process -Id $Id -ErrorAction SilentlyContinue } else { Get-Process -Name $Process -ErrorAction SilentlyContinue })
if (-not $targets) { throw "Not running: $($Process + $Id -join ', ')" }
$dwm = @(Get-Process -Name dwm -ErrorAction SilentlyContinue)
$cores = [Environment]::ProcessorCount
$ids = $targets.Id
function CpuTime($list) { $t = 0.0; foreach ($p in $list) { $p.Refresh(); $t += $p.TotalProcessorTime.TotalMilliseconds }; $t }
function GpuShare($samples, $ids) {
  $byType = @{}
  foreach ($s in $samples) {
    if ($s.InstanceName -match '^pid_(\d+)_.*engtype_(.+)$' -and $ids -contains [int]$Matches[1]) { $byType[$Matches[2]] += $s.CookedValue }
  }
  if ($byType.Count) { ($byType.Values | Measure-Object -Maximum).Maximum } else { 0 }
}
$gpu = @(); $dwmGpu = @()
$before = CpuTime $targets; $clock = [Diagnostics.Stopwatch]::StartNew()
Get-Counter '\GPU Engine(*)\Utilization Percentage' -SampleInterval 1 -MaxSamples $Seconds -ErrorAction SilentlyContinue | ForEach-Object {
  $gpu += GpuShare $_.CounterSamples $ids
  if ($dwm) { $dwmGpu += GpuShare $_.CounterSamples $dwm.Id }
}
$elapsed = $clock.Elapsed.TotalMilliseconds
$cpu = ((CpuTime $targets) - $before) / $elapsed / $cores * 100
$vram = 0
try { foreach ($s in (Get-Counter '\GPU Process Memory(*)\Dedicated Usage').CounterSamples) { if ($s.InstanceName -match '^pid_(\d+)_' -and $ids -contains [int]$Matches[1]) { $vram += $s.CookedValue } } } catch {}
$result = [ordered]@{
  label = $Label; seconds = [math]::Round($elapsed / 1000, 1); processes = $targets.Count
  cpu_percent = [math]::Round($cpu, 3)
  gpu_percent = [math]::Round(($gpu | Measure-Object -Average).Average, 2)
  dwm_gpu_percent = [math]::Round(($dwmGpu | Measure-Object -Average).Average, 2)
  working_set_mb = [math]::Round(($targets | Measure-Object WorkingSet64 -Sum).Sum / 1MB, 1)
  private_mb = [math]::Round(($targets | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB, 1)
  vram_mb = [math]::Round($vram / 1MB, 1)
}
if ($Json) { $result | ConvertTo-Json -Compress } else { [pscustomobject]$result | Format-List }
