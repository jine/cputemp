@echo off
rem Double-click to install or update msitemp: asks for administrator rights and runs install.ps1.
setlocal
set "HERE=%~dp0"
if not exist "%HERE%install.ps1" goto packed
if not exist "%HERE%msitemp.exe" goto packed
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "$q = [char]34; try { Start-Process ($PSHOME + '\powershell.exe') -Verb RunAs -ArgumentList ('-NoProfile -NoExit -ExecutionPolicy Bypass -File ' + $q + $env:HERE + 'install.ps1' + $q) -ErrorAction Stop } catch { Write-Host $_.Exception.Message; exit 1 }"
if errorlevel 1 pause
exit /b
:packed
echo Unpack the whole zip file first, then run install.cmd from the new folder.
pause
exit /b 1
