param([int]$Seconds = 120, [int]$IntervalMs = 500)
Add-Type @"
using System;
using System.Text;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public class M9 {
  public delegate bool EnumProc(IntPtr h, IntPtr p);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr p);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
}
"@
$root = (Get-Process valoradar -ErrorAction SilentlyContinue | Select-Object -First 1).Id
if (-not $root) { Write-Output "not running"; exit 1 }
function Tree([int]$r) {
  $l = New-Object System.Collections.Generic.List[int]; $q = New-Object System.Collections.Generic.Queue[int]; $q.Enqueue($r)
  while ($q.Count -gt 0) { $c = $q.Dequeue(); if (-not $l.Contains($c)) { $l.Add($c) }
    Get-CimInstance Win32_Process -Filter "ParentProcessId=$c" -ErrorAction SilentlyContinue | ForEach-Object { $q.Enqueue([int]$_.ProcessId) } }
  return ,$l
}
function Shown([System.Collections.Generic.List[int]]$ids) {
  $script:v = $false
  $cb = [M9+EnumProc]{ param($h,$l)
    $sb = New-Object System.Text.StringBuilder 256
    [void][M9]::GetWindowTextW($h, $sb, 256)
    if ($sb.ToString() -eq 'Valoradar Overlay') {
      $pp = 0; [void][M9]::GetWindowThreadProcessId($h, [ref]$pp)
      if ($ids -contains [int]$pp -and [M9]::IsWindowVisible($h)) { $script:v = $true } }
    return $true }
  [void][M9]::EnumWindows($cb, [IntPtr]::Zero)
  return $script:v
}
$prev = @{}
foreach ($id in (Tree $root)) { $p = Get-Process -Id $id -ErrorAction SilentlyContinue; if ($p) { $prev[$id] = $p.TotalProcessorTime.TotalSeconds } }
$agg = @{}
foreach ($k in 'hidden','visible') { $agg[$k] = @{ cpu = 0.0; t = 0.0; ws = 0.0; priv = 0.0; n = 0; pc = 0.0 } }
$start = Get-Date; $last = $start
while (((Get-Date) - $start).TotalSeconds -lt $Seconds) {
  Start-Sleep -Milliseconds $IntervalMs
  $now = Get-Date; $ids = Tree $root
  $ws = 0.0; $priv = 0.0; $now2 = @{}
  foreach ($id in $ids) { $p = Get-Process -Id $id -ErrorAction SilentlyContinue
    if ($p) { $ws += $p.WorkingSet64; $priv += $p.PrivateMemorySize64; $now2[$id] = $p.TotalProcessorTime.TotalSeconds } }
  $dt = ($now - $last).TotalSeconds; $last = $now
  if ($dt -le 0) { continue }
  $d = 0.0
  foreach ($k in $now2.Keys) { if ($prev.ContainsKey($k)) { $d += [Math]::Max(0.0, $now2[$k] - $prev[$k]) } }
  $prev = $now2
  $key = if (Shown $ids) { 'visible' } else { 'hidden' }
  $a = $agg[$key]
  $a.cpu += $d / $dt * 100.0; $a.t += $dt; $a.ws += $ws; $a.priv += $priv; $a.n++; $a.pc += $ids.Count
}
$mb = 1048576.0
foreach ($k in 'hidden','visible') { $a = $agg[$k]
  $cpu = if ($a.t -gt 0) { $a.cpu / $a.t } else { 0 }
  Write-Output ("{0,-8} samples={1,-4} time={2,4:N0}s cpu={3,6:N3}% ws={4,6:N1}MB private={5,6:N1}MB procs={6:N1}" -f $k, $a.n, $a.t, $cpu, ($(if($a.n -gt 0){$a.ws/$a.n/$mb}else{0})), ($(if($a.n -gt 0){$a.priv/$a.n/$mb}else{0})), ($(if($a.n -gt 0){$a.pc/$a.n}else{0})) ) }
Write-Output ("tcp: " + @(Get-NetTCPConnection -OwningProcess $root -ErrorAction SilentlyContinue).Count)
