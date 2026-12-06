# install-check.ps1 <folder>: installs the setup.exe and the MSI in <folder> one after the other, opens a made-up
# cheat file the way a double click does (the shell's open verb), checks that the installed Mistel starts with it
# and opens it in a tab, and that a second file opened while it runs goes to the same window; then uninstalls and
# checks that the program, its entries and its file types are gone.
# The App release workflow runs it; the MSI needs an administrator, which the runner is.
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
  Set-Content -Encoding utf8 $f $cheat
  $f
}

# Mistel keeps its open tabs in the webview's local storage, here however it was installed.
$profileDir = Join-Path $env:LOCALAPPDATA 'io.github.davdxpx.mistel'
function Wait-Tab($file) {
  foreach ($i in 1..45) {
    python "$PSScriptRoot\in_local_storage.py" $profileDir (Split-Path -Leaf $file)
    if ($LASTEXITCODE -eq 0) { return $true }
    Start-Sleep 1
  }
  $false
}

# New names each time, as the tabs of an earlier run come back.
function Check-Opens($exe) {
  $id = Get-Random
  $first = New-Cheat "lumen-drift-$id.mncf"
  $second = New-Cheat "night-tide-$id.mncf"
  Start-Process $first
  $proc = $null
  foreach ($i in 1..30) {
    Start-Sleep 1
    $proc = Get-CimInstance Win32_Process -Filter "Name='mistel.exe'" | Where-Object { $_.CommandLine -like "*lumen-drift-$id.mncf*" }
    if ($proc) { break }
  }
  Check ($proc -and $proc.ExecutablePath -eq $exe) "opening a .mncf starts $exe with the file"
  Check (Wait-Tab $first) 'the file is open in a tab'
  Start-Process $second
  Check (Wait-Tab $second) 'a second .mncf opened while Mistel runs is in a tab too'
  $others = $null
  foreach ($i in 1..15) {
    $others = Get-Process mistel -ErrorAction SilentlyContinue | Where-Object Id -ne $proc.ProcessId
    if (-not $others) { break }
    Start-Sleep 1
  }
  Check (-not $others) 'the second start handed its file to the open window and ended'
  Check (Get-Process -Id $proc.ProcessId -ErrorAction SilentlyContinue) 'Mistel is still running'
  Stop-Process -Id $proc.ProcessId -Force
  Start-Sleep 2
}

# The file type each extension points to, so that it can be checked to be gone after the uninstall.
$script:types = @{}
function Check-Types($root, $there) {
  foreach ($ext in '.mncf', '.mncp') {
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

# The setup.exe: for the current user, no administrator.
$setup = (Get-ChildItem $Folder -Filter '*-setup.exe').FullName
$p = Start-Process $setup -ArgumentList '/S' -Wait -PassThru
Check ($p.ExitCode -eq 0) "setup.exe /S ended with 0"
$dir = Join-Path $env:LOCALAPPDATA 'Mistel'
Check (Test-Path "$dir\mistel.exe") "mistel.exe is in $dir"
Check (Uninstall-Entry 'HKCU:') 'an uninstall entry for the current user'
Check (-not (Uninstall-Entry 'HKLM:')) 'no uninstall entry for all users'
Check-Types 'HKCU:' $true
Check-Opens "$dir\mistel.exe"
$p = Start-Process "$dir\uninstall.exe" -ArgumentList '/S' -Wait -PassThru
Check ($p.ExitCode -eq 0) 'uninstall.exe /S ended with 0'
Start-Sleep 5  # the uninstaller copies itself away and finishes from there
Check (-not (Test-Path $dir)) "$dir is gone"
Check (-not (Uninstall-Entry 'HKCU:')) 'the uninstall entry is gone'
Check (-not (Test-Path 'HKCU:\Software\The Mistel contributors')) 'the install folder is forgotten'
Check-Types 'HKCU:' $false

# The MSI: for all users of the computer.
$msi = (Get-ChildItem $Folder -Filter '*.msi').FullName
$p = Start-Process msiexec.exe -ArgumentList "/i `"$msi`" /qn /l*v `"$demo\msi-install.log`"" -Wait -PassThru
Check ($p.ExitCode -eq 0) "msiexec /i ended with 0"
$dir = Join-Path $env:ProgramFiles 'Mistel'
Check (Test-Path "$dir\mistel.exe") "mistel.exe is in $dir"
Check (Uninstall-Entry 'HKLM:') 'an uninstall entry for all users'
Check-Types 'HKLM:' $true
Check-Opens "$dir\mistel.exe"
$p = Start-Process msiexec.exe -ArgumentList "/x `"$msi`" /qn /l*v `"$demo\msi-remove.log`"" -Wait -PassThru
Check ($p.ExitCode -eq 0) "msiexec /x ended with 0"
Check (-not (Test-Path "$dir\mistel.exe")) "mistel.exe is gone from $dir"
Check (-not (Uninstall-Entry 'HKLM:')) 'the uninstall entry is gone'
Check-Types 'HKLM:' $false

Write-Host 'install-check: both Windows installers install, open cheat files in one window and uninstall cleanly'
