param([int]$Seconds = 30)
$root = (Get-Process valoradar -ErrorAction SilentlyContinue | Select-Object -First 1).Id
if (-not $root) { Write-Output "not running"; exit 1 }
$q = New-Object System.Collections.Generic.Queue[int]; $q.Enqueue($root)
$ids = New-Object System.Collections.Generic.List[int]
while ($q.Count -gt 0) { $c = $q.Dequeue(); if (-not $ids.Contains($c)) { $ids.Add($c) }
  Get-CimInstance Win32_Process -Filter "ParentProcessId=$c" -ErrorAction SilentlyContinue | ForEach-Object { $q.Enqueue([int]$_.ProcessId) } }
$before = @{}
foreach ($id in $ids) { $p = Get-Process -Id $id -ErrorAction SilentlyContinue; if ($p) { $before[$id] = $p.TotalProcessorTime.TotalSeconds } }
Start-Sleep -Seconds $Seconds
$total = 0.0
foreach ($id in $ids) {
  $p = Get-Process -Id $id -ErrorAction SilentlyContinue
  if ($p -and $before.ContainsKey($id)) {
    $delta = $p.TotalProcessorTime.TotalSeconds - $before[$id]
    $total += $delta
    $cmd = (Get-CimInstance Win32_Process -Filter "ProcessId=$id" -ErrorAction SilentlyContinue).CommandLine
    $tag = if ($cmd -match '--type=([a-z-]+)') { $matches[1] } else { 'browser/main' }
    Write-Output ("{0,-6} {1,-16} ms={2,7:N1} cpu={3,6:N3}%" -f $p.ProcessName, $tag, ($delta*1000), ($delta/$Seconds*100))
  }
}
Write-Output ("TOTAL {0:N1} ms over {1}s = {2:N3}% of one core" -f ($total*1000), $Seconds, ($total/$Seconds*100))
