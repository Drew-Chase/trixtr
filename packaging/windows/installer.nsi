; Trixtr's setup.exe. Built by package.ps1. `/S` installs without asking anything.
;
; It installs for the person running it, without admin rights, so Trixtr can update itself later.
; The registry values are read by src-actix/update, and installer.wxs writes the same ones.

Unicode true
ManifestDPIAware true

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "Sections.nsh"
!include "x64.nsh"

!define APP_NAME      "Trixtr"
!define APP_EXE       "trixtr.exe"
!define APP_PUBLISHER "Drew Chase"
!define APP_URL       "https://github.com/Drew-Chase/trixtr"
!define UNINST_KEY    "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}"

Name "${APP_NAME}"
OutFile "${OUT_FILE}"
RequestExecutionLevel user
SetCompressor /SOLID lzma
InstallDir "$LOCALAPPDATA\Programs\${APP_NAME}"
InstallDirRegKey HKCU "Software\${APP_NAME}" "InstallPath"

VIProductVersion "${APP_VERSION_NUMERIC}.0"
VIAddVersionKey "ProductName" "${APP_NAME}"
VIAddVersionKey "CompanyName" "${APP_PUBLISHER}"
VIAddVersionKey "LegalCopyright" "${APP_PUBLISHER}, GPL-3.0-or-later"
VIAddVersionKey "FileDescription" "${APP_NAME} Setup"
VIAddVersionKey "FileVersion" "${APP_VERSION}"
VIAddVersionKey "ProductVersion" "${APP_VERSION}"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_COMPONENTSPAGE_NODESC
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "Start ${APP_NAME} and open it in the browser"
!define MUI_FINISHPAGE_RUN_FUNCTION "StartApp"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "${APP_NAME} needs 64-bit Windows." /SD IDOK
    Abort
  ${EndIf}
  ReadRegStr $0 HKCU "Software\${APP_NAME}" "InstalledBy"
  ${If} $0 == "msi"
    MessageBox MB_OK|MB_ICONSTOP "${APP_NAME} was installed with the .msi. Update it with that, or remove it first." /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

Function StartApp
  ExecShell "open" "$SMPROGRAMS\${APP_NAME}.lnk"
FunctionEnd

; Ends only the copy in this folder, not one running from somewhere else.
!macro StopApp UN
Function ${UN}StopApp
  System::Call 'kernel32::SetEnvironmentVariable(t "TRIXTR_INSTALLED", t "$INSTDIR\${APP_EXE}")'
  ; The 64-bit PowerShell, as the other one does not see where 64-bit programs are
  nsExec::Exec `"$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -Command "Get-Process trixtr -ErrorAction SilentlyContinue | Where-Object Path -eq $$env:TRIXTR_INSTALLED | Stop-Process -Force -PassThru | Wait-Process -Timeout 15"`
  Pop $0
FunctionEnd
!macroend
!insertmacro StopApp ""
!insertmacro StopApp "un."

Section "${APP_NAME}" SecApp
  SectionIn RO
  Call StopApp

  SetOutPath "$INSTDIR"
  File "${SOURCE_DIR}\*.*"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  ; The server runs in a window of its own; closing that ends it.
  CreateShortcut "$SMPROGRAMS\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "--open" "$INSTDIR\${APP_EXE}" 0 SW_SHOWMINIMIZED

  WriteRegStr HKCU "Software\${APP_NAME}" "InstallPath" "$INSTDIR"
  WriteRegStr HKCU "Software\${APP_NAME}" "InstalledBy" "setup"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKCU "${UNINST_KEY}" "URLInfoAbout" "${APP_URL}"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE}"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
SectionEnd

Section "Start when I sign in" SecStartup
  CreateShortcut "$SMSTARTUP\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0 SW_SHOWMINIMIZED
SectionEnd

Section "Desktop shortcut" SecDesktop
  CreateShortcut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "--open" "$INSTDIR\${APP_EXE}" 0 SW_SHOWMINIMIZED
SectionEnd

; Installing again without them takes them away.
Section "-Unwanted shortcuts"
  ${IfNot} ${SectionIsSelected} ${SecStartup}
    Delete "$SMSTARTUP\${APP_NAME}.lnk"
  ${EndIf}
  ${IfNot} ${SectionIsSelected} ${SecDesktop}
    Delete "$DESKTOP\${APP_NAME}.lnk"
  ${EndIf}
SectionEnd

Section "Uninstall"
  Call un.StopApp

  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\msvcp140.dll"
  Delete "$INSTDIR\msvcp140_1.dll"
  Delete "$INSTDIR\vcruntime140.dll"
  Delete "$INSTDIR\vcruntime140_1.dll"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\*.trixtr-old-*"
  Delete "$INSTDIR\uninstall.exe"
  ; Only when nothing else is in it
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\${APP_NAME}.lnk"
  Delete "$SMSTARTUP\${APP_NAME}.lnk"
  Delete "$DESKTOP\${APP_NAME}.lnk"
  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "Software\${APP_NAME}"
  ; Settings and reading progress in %APPDATA%\trixtr stay, and so do all comics.
SectionEnd
