; msitemp-setup.exe: unpacks the files where only administrators can write and runs install.ps1, which does the work.
; Its uninstaller runs uninstall.ps1. Both take /S for silent and end with 1 when the script failed.
Unicode true
; tools/package.sh starts this in the main folder.
!cd dist
SetCompressor /SOLID lzma
!include LogicLib.nsh
!include x64.nsh
!define SETUP "$PROGRAMFILES64\msitemp.setup"
; NSIS is a 32-bit program, and would otherwise get the 32-bit PowerShell with other folders.
!define POWERSHELL "$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe"

Name "msitemp ${VERSION}"
OutFile "${OUT}"
RequestExecutionLevel admin
ShowInstDetails show
ShowUninstDetails show
BrandingText " "
VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "msitemp"
VIAddVersionKey ProductVersion "${VERSION}"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey FileDescription "Installs msitemp"
VIAddVersionKey LegalCopyright "Jim Nelin, MIT License"
; Says what will change before anything does. Not shown with /S.
PageEx license
  Caption ": what it does"
  LicenseText "Read what the setup will change on this computer, then choose Install." "Install"
  LicenseData setup.txt
PageExEnd
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles
UninstallText "This removes msitemp, its settings and its history."

; Expects the script and its arguments as PowerShell, and leaves the exit code in $0 and what was said in $1.
!macro Run what
  nsExec::ExecToStack /OEM `"${POWERSHELL}" -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "try { & (Join-Path ([Environment]::GetFolderPath('ProgramFiles')) ${what} } catch { $$_.Exception.Message; exit 1 }"`
  Pop $0
  Pop $1
  DetailPrint $1
!macroend

!macro Failed
  SetErrorLevel 1
  MessageBox MB_OK|MB_ICONSTOP "$1" /SD IDOK
  Abort
!macroend

Section
  ${IfNot} ${RunningX64}
    StrCpy $1 "msitemp needs 64-bit Windows."
    !insertmacro Failed
  ${EndIf}
  RMDir /r "${SETUP}"
  SetOutPath "${SETUP}"
  File msitemp.exe
  File install.ps1
  File uninstall.ps1
  File LICENSE
  File THIRD-PARTY.txt
  WriteUninstaller "${SETUP}\uninstall.exe"
  ; A folder that is in use cannot be deleted.
  SetOutPath "$WINDIR"
  !insertmacro Run "'msitemp.setup\install.ps1') -Version ${VERSION}"
  RMDir /r "${SETUP}"
  ${If} $0 != 0
    !insertmacro Failed
  ${EndIf}
SectionEnd

Section Uninstall
  SetOutPath "$WINDIR"
  !insertmacro Run "'msitemp\uninstall.ps1')"
  ${If} $0 != 0
    !insertmacro Failed
  ${EndIf}
SectionEnd
