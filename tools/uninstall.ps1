# Removes everything that install.ps1 made, and the history. Run as administrator.
# -Force: also while Boost is on. The case fans may then stay at full speed until MSI Center or the BIOS sets them.
#Requires -RunAsAdministrator
param([switch]$Force)
$ErrorActionPreference = 'Stop'
# Modules only from Windows itself, not from the folders of the user.
$env:PSModulePath = Join-Path $PSHOME 'Modules'
$task = 'msitemp reader'
$programs = [Environment]::GetFolderPath('ProgramFiles')
$program = Join-Path $programs 'msitemp'
$data = Join-Path ([Environment]::GetFolderPath('CommonApplicationData')) 'msitemp'
$old = Join-Path $programs 'msitemp.old-data'
if (Test-Path -LiteralPath $data) {
  # Anybody may make a folder there, with links in it for us to follow.
  if ((Get-Item -LiteralPath $data -Force).Attributes -band [IO.FileAttributes]::ReparsePoint -or
      (Get-Acl -LiteralPath $data).GetOwner([Security.Principal.SecurityIdentifier]).Value -ne 'S-1-5-32-544') {
    throw "$data was not made by install.ps1. Look at it and delete it yourself. Nothing was changed."
  }
  # Only the reader can put the curves back.
  if (-not $Force -and (Test-Path -LiteralPath (Join-Path $data 'fans.json'))) {
    throw 'The case fans are not back on their own curves. Switch "Boost case fans" off in the menu of msitemp, wait half a minute and try again, or use -Force. Nothing was changed.'
  }
}
if (Get-ScheduledTask -TaskName $task -ErrorAction SilentlyContinue) {
  Stop-ScheduledTask -TaskName $task
  Unregister-ScheduledTask -TaskName $task -Confirm:$false
}
Get-Process msitemp -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq "$program\msitemp.exe" } | Stop-Process -Force -PassThru | Wait-Process -Timeout 10
# First to where nobody can exchange it.
if (Test-Path -LiteralPath $old) { Remove-Item -LiteralPath $old -Recurse -Force }
if (Test-Path -LiteralPath $data) { [IO.Directory]::Move($data, $old) }
foreach ($dir in $program, $old, (Join-Path $programs 'msitemp.new'), (Join-Path $programs 'msitemp.old')) {
  if (Test-Path -LiteralPath $dir) { Remove-Item -LiteralPath $dir -Recurse -Force }
}
Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name msitemp -ErrorAction SilentlyContinue
Remove-Item -Path 'HKCU:\Software\msitemp' -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item -Path 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\msitemp' -Recurse -Force -ErrorAction SilentlyContinue
'Removed.'
