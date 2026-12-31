# Installs or updates msitemp on Windows. Run as administrator, with msitemp.exe beside this file.
# -Version is given by msitemp-setup.exe, for the list of installed apps.
#Requires -RunAsAdministrator
param([string]$Version)
$ErrorActionPreference = 'Stop'
# Modules only from Windows itself, not from the folders of the user.
$env:PSModulePath = Join-Path $PSHOME 'Modules'
$task = 'msitemp reader'
# Windows is asked and not the environment, which any program of the user can change.
$programs = [Environment]::GetFolderPath('ProgramFiles')
$program = Join-Path $programs 'msitemp'
$data = Join-Path ([Environment]::GetFolderPath('CommonApplicationData')) 'msitemp'
$exe = Join-Path $program 'msitemp.exe'
$source = Join-Path $PSScriptRoot 'msitemp.exe'
# Only administrators can write in Program Files, so nobody can interfere with what lies here meanwhile.
$new = Join-Path $programs 'msitemp.new'
$oldProgram = Join-Path $programs 'msitemp.old'
$oldData = Join-Path $programs 'msitemp.old-data'
$listed = 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\msitemp'
$uninstaller = Join-Path $PSScriptRoot 'uninstall.exe'

function Run($file) {
  & $file @args | Out-Null
  if ($LASTEXITCODE) { throw "$file $args failed: $LASTEXITCODE" }
}
# Anybody may make a folder in ProgramData, with links in it for us to follow.
function Test-Ours($dir) {
  if ((Get-Item -LiteralPath $dir -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "$dir is a link" }
  if ((Get-Acl -LiteralPath $dir).GetOwner([Security.Principal.SecurityIdentifier]).Value -ne 'S-1-5-32-544') {
    throw "$dir was not made by this script. Look at what is in it, delete it, and try again."
  }
}
function New-Closed {
  if (Test-Path -LiteralPath $new) { Remove-Item -LiteralPath $new -Recurse -Force }
  New-Item -ItemType Directory -Path $new | Out-Null
  # SYSTEM and Administrators: everything. Users: read.
  Run icacls.exe $new /setowner '*S-1-5-32-544'
  Run icacls.exe $new /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' '*S-1-5-32-545:(OI)(CI)RX'
}

# Before anything is stopped or removed.
if (-not [Environment]::Is64BitProcess) { throw 'This needs the 64-bit PowerShell. Nothing was changed.' }
if (-not (Test-Path -LiteralPath $source -PathType Leaf)) { throw "$source is missing. Nothing was changed." }
$me = [Security.Principal.WindowsIdentity]::GetCurrent()
$session = (Get-Process -Id $PID).SessionId
$desktop = @(Get-CimInstance Win32_Process -Filter "Name='explorer.exe' AND SessionId=$session" |
  ForEach-Object { (Invoke-CimMethod -InputObject $_ -MethodName GetOwnerSid).Sid } | Where-Object { $_ })
if ($desktop -and $desktop -notcontains $me.User.Value) {
  throw "This runs as $($me.Name), but somebody else is logged on. The account that is to use msitemp must itself be an administrator. Nothing was changed."
}
# Only one can run at a time, so one from another folder would keep the new one from starting.
$others = @(Get-Process msitemp -ErrorAction SilentlyContinue | Where-Object { $_.SessionId -eq $session -and $_.Path -and $_.Path -ne $exe })
if ($others) { throw "msitemp already runs from $($others.Path -join ' and '). Close it and try again. Nothing was changed." }
if (Test-Path -LiteralPath $data) { Test-Ours $data }

Get-ScheduledTask -TaskName $task -ErrorAction SilentlyContinue | Stop-ScheduledTask
# The tray and the reader, but only the ones that were installed here.
Get-Process msitemp -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } | Stop-Process -Force -PassThru | Wait-Process -Timeout 10

# An earlier update may have stopped halfway.
if (Test-Path -LiteralPath $oldData) {
  if (Test-Path -LiteralPath $data) { Remove-Item -LiteralPath $oldData -Recurse -Force } else { [IO.Directory]::Move($oldData, $data) }
}
if (Test-Path -LiteralPath $oldProgram) { Remove-Item -LiteralPath $oldProgram -Recurse -Force }

# Each folder is made anew, so that nobody else can own it or have put anything in it. The old one is deleted last.
New-Closed
Copy-Item -LiteralPath $source -Destination $new
# Windows marks what was downloaded, and would ask again at every start.
Unblock-File -LiteralPath (Join-Path $new 'msitemp.exe')
if (Test-Path -LiteralPath $uninstaller) {
  'uninstall.exe', 'uninstall.ps1', 'LICENSE', 'THIRD-PARTY.txt' |
    ForEach-Object { Copy-Item -LiteralPath (Join-Path $PSScriptRoot $_) -Destination $new }
}
if (Test-Path -LiteralPath $program) { [IO.Directory]::Move($program, $oldProgram) }
[IO.Directory]::Move($new, $program)

New-Closed
if (Test-Path -LiteralPath $data) {
  [IO.Directory]::Move($data, $oldData)
  # Once more, now that nobody can exchange it.
  Test-Ours $oldData
  # The history goes along, and the fan curves that are to be put back. Copies get the rights of the new folder.
  Get-ChildItem -LiteralPath $oldData -File | Where-Object { $_.Name -match '^((hour|day)-\d+\.txt|fans\.json)$' } |
    Copy-Item -Destination $new
}
# Fails if somebody has taken the name.
[IO.Directory]::Move($new, $data)
foreach ($dir in $oldProgram, $oldData) {
  if (Test-Path -LiteralPath $dir) { Remove-Item -LiteralPath $dir -Recurse -Force }
}

# In the list of installed apps, but only if the uninstaller is there.
if (Test-Path -LiteralPath $listed) { Remove-Item -LiteralPath $listed -Recurse -Force }
if (Test-Path -LiteralPath $uninstaller) {
  New-Item -Path $listed -Force | Out-Null
  $remove = '"' + (Join-Path $program 'uninstall.exe') + '"'
  $values = @{
    DisplayName = 'msitemp'; DisplayVersion = $Version; Publisher = 'Jim Nelin'; DisplayIcon = $exe
    InstallLocation = $program; URLInfoAbout = 'https://github.com/jine/msitemp'
    UninstallString = $remove; QuietUninstallString = "$remove /S"
  }
  foreach ($name in $values.Keys) { New-ItemProperty -LiteralPath $listed -Name $name -Value $values[$name] | Out-Null }
  $size = [int]((Get-ChildItem -LiteralPath $program -File | Measure-Object Length -Sum).Sum / 1KB)
  foreach ($pair in ('NoModify', 1), ('NoRepair', 1), ('EstimatedSize', $size)) {
    New-ItemProperty -LiteralPath $listed -Name $pair[0] -Value $pair[1] -PropertyType DWord | Out-Null
  }
}

# Priority 4 is normal. The default, 7, gets no time when the CPU is busy, which is when the reading matters.
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable `
  -Priority 4 -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew -RestartCount 10 -RestartInterval (New-TimeSpan -Minutes 1)
Register-ScheduledTask -Force -TaskName $task -Description 'Reads the CPU temperature from MSI Center and writes it to ProgramData\msitemp.' `
  -Action (New-ScheduledTaskAction -Execute $exe -Argument 'reader') `
  -Trigger (New-ScheduledTaskTrigger -AtLogOn -User $me.Name) `
  -Principal (New-ScheduledTaskPrincipal -UserId $me.Name -LogonType Interactive -RunLevel Highest) `
  -Settings $settings | Out-Null
Start-ScheduledTask -TaskName $task

# Through Explorer, so that the tray does not get administrator rights.
explorer.exe $exe
"Installed in $program. The task is '$task'."
