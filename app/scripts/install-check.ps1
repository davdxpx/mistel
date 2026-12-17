# install-check.ps1 <folder>: installs the native GPUI setup.exe in <folder>, verifies CLI + shortcuts +
# file associations (.mncf/.mncp/.pnk), tests single-instance handoff via open_tabs.json, and uninstalls cleanly.
param([Parameter(Mandatory)] [string] $Folder)
$ErrorActionPreference = 'Stop'

function Fail($what) { Write-Host "::error::$what"; exit 1 }
function Check($ok, $what) { if (-not $ok) { Fail $what }; Write-Host "ok: $what" }

$demo = Join-Path ([IO.Path]::GetTempPath()) 'mistel-install-check'
New-Item -ItemType Directory -Force $demo | Out-Null
$cheat = @'
format = "mncf/1"
name = "Lumen Drift cheats"

[game]
platform = "switch"
id = "0100000000ABC000"

[[cheat]]
id = "moon-jump"
name = "Moon jump"
  [[cheat.write]]
  at = { region = "heap", offset = 0x40 }
  type = "u8"
  value = 1
'@

function New-Cheat($name) {
  $f = Join-Path $demo $name
  [IO.File]::WriteAllText($f, $cheat, [Text.UTF8Encoding]::new($false))
  $f
}

$dataDir = Join-Path $env:LOCALAPPDATA 'io.github.davdxpx.mistel'
$tabsFile = Join-Path $dataDir 'open_tabs.json'
function Wait-Tab($leafName) {
  foreach ($i in 1..40) {
    if (Test-Path $tabsFile) {
      $raw = Get-Content -Raw -Encoding utf8 $tabsFile -ErrorAction SilentlyContinue
      if ($raw -and $raw.Contains($leafName)) { return $true }
    }
    Start-Sleep -Milliseconds 500
  }
  $false
}

function Show-OpenDiagnostics($proc) {
  if ($proc) {
    $alive = Get-Process -Id $proc.ProcessId -ErrorAction SilentlyContinue
    Write-Host "diag: mistel-app PID $($proc.ProcessId) alive=$([bool]$alive)"
  }
  if (Test-Path $dataDir) {
    $items = Get-ChildItem -Force $dataDir | ForEach-Object { "$($_.Name) ($($_.Length)B)" }
    Write-Host "diag: dataDir ($dataDir): $($items -join ', ')"
  } else {
    Write-Host "diag: dataDir missing: $dataDir"
  }
  if (Test-Path $tabsFile) {
    Write-Host "diag: open_tabs.json:`n$(Get-Content -Raw -Encoding utf8 $tabsFile)"
  }
}

function Check-Opens($exe) {
  $id = Get-Random
  $first = New-Cheat "lumen-drift-$id.mncf"
  $second = New-Cheat "night-tide-$id.mncf"
  Start-Process $first
  $proc = $null
  foreach ($i in 1..30) {
    Start-Sleep 1
    $proc = Get-CimInstance Win32_Process -Filter "Name='mistel-app.exe'" | Where-Object { $_.CommandLine -like "*lumen-drift-$id.mncf*" }
    if ($proc) { break }
  }
  Check ($proc -and $proc.ExecutablePath -eq $exe) "opening a .mncf starts $exe with the file"
  $firstRecorded = Wait-Tab (Split-Path -Leaf $first)
  if (-not $firstRecorded) { Show-OpenDiagnostics $proc }
  Check $firstRecorded 'first .mncf recorded in open_tabs.json'
  $p = Start-Process $second -PassThru
  Check ($p -and $p.WaitForExit(30000)) 'second .mncf handed off to running window and exited'
  $secondRecorded = Wait-Tab (Split-Path -Leaf $second)
  if (-not $secondRecorded) { Show-OpenDiagnostics $proc }
  Check $secondRecorded 'second .mncf recorded in open_tabs.json'
  Check (Get-Process -Id $proc.ProcessId -ErrorAction SilentlyContinue) 'mistel-app is still running'
  Stop-Process -Id $proc.ProcessId -Force
  Start-Sleep 2
}

$script:types = @{}
function Check-Types($root, $there) {
  foreach ($ext in '.mncf', '.mncp', '.pnk') {
    $key = "$root\Software\Classes\$ext"
    if ($there) {
      $class = if (Test-Path $key) { (Get-ItemProperty $key).'(default)' } else { $null }
      Check ($class -and (Test-Path "$root\Software\Classes\$class")) "$ext is registered in $root (as $class)"
      $script:types[$ext] = $class
    } else {
      Check (-not (Test-Path $key)) "$ext is gone from $root"
      Check (-not (Test-Path "$root\Software\Classes\$($script:types[$ext])")) "$($script:types[$ext]) is gone from $root"
    }
  }
}

function Uninstall-Entry($root) {
  Get-ItemProperty "$root\Software\Microsoft\Windows\CurrentVersion\Uninstall\*" -ErrorAction SilentlyContinue |
    Where-Object DisplayName -eq 'Mistel'
}

$setup = (Get-ChildItem $Folder -Filter '*-setup.exe').FullName
$p = Start-Process $setup -ArgumentList '/S' -Wait -PassThru
Check ($p.ExitCode -eq 0) "setup.exe /S ended with 0"

$dir = Join-Path $env:LOCALAPPDATA 'Mistel'
Check (Test-Path "$dir\mistel-app.exe") "mistel-app.exe is in $dir"
Check (Test-Path "$dir\mistel.exe") "mistel.exe CLI is in $dir"
Check (Uninstall-Entry 'HKCU:') 'an uninstall entry for the current user'

$startLnk = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Mistel\Mistel.lnk'
$desktopLnk = Join-Path $env:USERPROFILE 'Desktop\Mistel.lnk'
$wsh = New-Object -ComObject WScript.Shell
Check ((Test-Path $startLnk) -and ($wsh.CreateShortcut($startLnk).TargetPath -eq "$dir\mistel-app.exe")) 'Start Menu shortcut points to mistel-app.exe'
Check ((Test-Path $desktopLnk) -and ($wsh.CreateShortcut($desktopLnk).TargetPath -eq "$dir\mistel-app.exe")) 'Desktop shortcut points to mistel-app.exe'

$bytes = [IO.File]::ReadAllBytes("$dir\mistel-app.exe")
$peOff = [BitConverter]::ToInt32($bytes, 0x3c)
$magic = [BitConverter]::ToUInt16($bytes, $peOff + 24)
$optOff = $peOff + 24 + $(if ($magic -eq 0x20b) { 112 } else { 96 })
$rsrcSize = [BitConverter]::ToUInt32($bytes, $optOff + 2 * 8 + 4)
Check ($rsrcSize -gt 8192) "mistel-app.exe embeds application icon resource ($rsrcSize bytes)"

Check-Types 'HKCU:' $true
Check-Opens "$dir\mistel-app.exe"

# Installing again while the CLI runs (as an MCP server would): the busy file is renamed, not a write error.
$psi = [Diagnostics.ProcessStartInfo]::new("$dir\mistel.exe", 'mcp')
$psi.UseShellExecute = $false; $psi.RedirectStandardInput = $true; $psi.RedirectStandardOutput = $true; $psi.CreateNoWindow = $true
$cli = [Diagnostics.Process]::Start($psi)
Start-Sleep 1
Check (-not $cli.HasExited) 'the CLI runs as an MCP server from the install folder'
$p = Start-Process $setup -ArgumentList '/S' -Wait -PassThru
Check ($p.ExitCode -eq 0) 'setup.exe /S over a running CLI ended with 0'
Check ((Test-Path "$dir\mistel.exe") -and (Get-ChildItem $dir -Filter 'mistel.exe.*.old')) 'the running CLI was set aside and replaced'
$cli.Kill(); $cli.WaitForExit()

# The in-app update: the app starts setup.exe /S /UPDATE=<its pid> /D=<folder> and quits. The installer waits for
# it, replaces the files without a window, keeps a deleted desktop shortcut deleted and starts Mistel again.
Remove-Item $desktopLnk
$app = Start-Process "$dir\mistel-app.exe" -PassThru
Start-Sleep 3
$p = Start-Process $setup -ArgumentList '/S', "/UPDATE=$($app.Id)", "/D=$dir" -PassThru
$null = $p.Handle # keeps the exit code readable
Start-Sleep 3
Check (-not $p.HasExited) 'the update waits while the app still runs'
Stop-Process -Id $app.Id
Check ($p.WaitForExit(60000) -and $p.ExitCode -eq 0) 'the update ended with 0 once the app quit'
Check (-not (Get-ChildItem $dir -Filter '*.old')) 'nothing was set aside: the app had quit, the old CLI file is cleaned up'
Check (-not (Test-Path $desktopLnk)) 'the update did not bring back the deleted desktop shortcut'
$again = $null
foreach ($i in 1..20) {
  $again = Get-CimInstance Win32_Process -Filter "Name='mistel-app.exe'" | Where-Object { $_.ExecutablePath -eq "$dir\mistel-app.exe" }
  if ($again) { break }
  Start-Sleep 1
}
Check $again 'the update started Mistel again'
$again | ForEach-Object { Stop-Process -Id $_.ProcessId -Force }
Start-Sleep 2

$p = Start-Process "$dir\uninstall.exe" -ArgumentList '/S' -Wait -PassThru
Check ($p.ExitCode -eq 0) 'uninstall.exe /S ended with 0'
Start-Sleep 5
Check (-not (Test-Path $dir)) "$dir is gone"
Check (-not (Test-Path $startLnk)) 'Start Menu shortcut is gone'
Check (-not (Test-Path $desktopLnk)) 'Desktop shortcut is gone'
Check (-not (Uninstall-Entry 'HKCU:')) 'the uninstall entry is gone'
Check-Types 'HKCU:' $false

Write-Host 'install-check: Windows native setup installs, handles single-instance files, and uninstalls cleanly'
