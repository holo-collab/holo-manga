; Holo Manga Windows x64 Installer (NSIS 3, Unicode, per-user, no UAC prompt)
; Compiled by tools/package-windows-installer.sh via makensis.

Unicode True
ManifestDPIAware true
SetCompressor /SOLID lzma

!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"
!include "x64.nsh"

!ifndef APP_VERSION
  !define APP_VERSION "0.3.2"
!endif
!ifndef APP_VI_VERSION
  !define APP_VI_VERSION "0.3.2.0"
!endif
!ifndef STAGE_DIR
  !error "STAGE_DIR must be defined"
!endif
!ifndef OUT_FILE
  !error "OUT_FILE must be defined"
!endif

!define APP_NAME "Holo Manga"
!define APP_PUBLISHER "holo-collab"
!define APP_URL "https://github.com/holo-collab/holo-manga"
!define APP_EXE "Holo Manga.exe"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\HoloManga"
!define APP_REG_KEY "Software\Holo Manga"

Name "${APP_NAME} ${APP_VERSION}"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\${APP_NAME}"
InstallDirRegKey HKCU "${APP_REG_KEY}" "InstallDir"
RequestExecutionLevel user
BrandingText "${APP_NAME} ${APP_VERSION}"

VIProductVersion "${APP_VI_VERSION}"
VIAddVersionKey "ProductName" "${APP_NAME}"
VIAddVersionKey "CompanyName" "${APP_PUBLISHER}"
VIAddVersionKey "FileDescription" "${APP_NAME} Setup"
VIAddVersionKey "FileVersion" "${APP_VERSION}"
VIAddVersionKey "ProductVersion" "${APP_VERSION}"
VIAddVersionKey "LegalCopyright" "Apache-2.0"

!define MUI_ABORTWARNING
!define MUI_ICON "${STAGE_DIR}/holo.ico"
!define MUI_UNICON "${STAGE_DIR}/holo.ico"
!define MUI_COMPONENTSPAGE_NODESC
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Launch ${APP_NAME}"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

; Checks whether an existing executable is locked by a running instance.
; In silent mode (/S), retries for up to 15 seconds while an updating app finishes exiting.
!macro CheckAppNotRunning EXE_PATH TAG
  ${If} ${FileExists} "${EXE_PATH}"
    StrCpy $1 0
    check_running_loop_${TAG}:
    ClearErrors
    FileOpen $0 "${EXE_PATH}" a
    ${If} ${Errors}
      IfSilent 0 check_running_prompt_${TAG}
      IntOp $1 $1 + 1
      ${If} $1 > 60
        Abort
      ${EndIf}
      Sleep 250
      Goto check_running_loop_${TAG}
      check_running_prompt_${TAG}:
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION \
        "${APP_NAME} appears to be running.$\r$\n$\r$\nPlease close ${APP_NAME} and click Retry to continue." \
        IDRETRY check_running_loop_${TAG}
      Abort
    ${Else}
      FileClose $0
    ${EndIf}
  ${EndIf}
!macroend

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "${APP_NAME} requires 64-bit Windows (x64)."
    Abort
  ${EndIf}
FunctionEnd

Function .onInstSuccess
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/RELAUNCH" $1
  ${IfNot} ${Errors}
    Exec '"$INSTDIR\${APP_EXE}"'
  ${EndIf}
FunctionEnd

Section "${APP_NAME} (required)" SecApp
  SectionIn RO

  !insertmacro CheckAppNotRunning "$INSTDIR\${APP_EXE}" inst

  SetOutPath "$INSTDIR"
  File "${STAGE_DIR}/${APP_EXE}"
  File "${STAGE_DIR}/holo-browser.exe"
  File "${STAGE_DIR}/holo-ffmpeg.dll"

  WriteUninstaller "$INSTDIR\Uninstall.exe"

  ; Start Menu shortcuts
  CreateDirectory "$SMPROGRAMS\${APP_NAME}"
  CreateShortCut "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk" \
    "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0 SW_SHOWNORMAL "" \
    "Read manga and watch anime from Mihon and Aniyomi extensions"
  CreateShortCut "$SMPROGRAMS\${APP_NAME}\Uninstall ${APP_NAME}.lnk" \
    "$INSTDIR\Uninstall.exe"

  ; Remember install dir for future upgrades
  WriteRegStr HKCU "${APP_REG_KEY}" "InstallDir" "$INSTDIR"

  ; Windows Settings -> Installed Apps / Add or Remove Programs
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKCU "${UNINST_KEY}" "URLInfoAbout" "${APP_URL}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE},0"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" "$0"

  ; Register holomanga:// URL protocol for one-click website repo/extension adding
  WriteRegStr HKCU "Software\Classes\holomanga" "" "URL:Holo Manga Protocol"
  WriteRegStr HKCU "Software\Classes\holomanga" "URL Protocol" ""
  WriteRegStr HKCU "Software\Classes\holomanga\DefaultIcon" "" "$INSTDIR\${APP_EXE},0"
  WriteRegStr HKCU "Software\Classes\holomanga\shell\open\command" "" '"$INSTDIR\${APP_EXE}" "%1"'
SectionEnd

Section "Desktop Shortcut" SecDesktop
  SetOutPath "$INSTDIR"
  CreateShortCut "$DESKTOP\${APP_NAME}.lnk" \
    "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0 SW_SHOWNORMAL "" \
    "Read manga and watch anime from Mihon and Aniyomi extensions"
SectionEnd

Section "Uninstall"
  !insertmacro CheckAppNotRunning "$INSTDIR\${APP_EXE}" uninst

  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\${APP_EXE}.old"
  Delete "$INSTDIR\${APP_EXE}.new"
  Delete "$INSTDIR\holo-browser.exe"
  Delete "$INSTDIR\holo-ffmpeg.dll"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}\Uninstall ${APP_NAME}.lnk"
  RMDir "$SMPROGRAMS\${APP_NAME}"
  Delete "$DESKTOP\${APP_NAME}.lnk"

  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "${APP_REG_KEY}"
  DeleteRegKey HKCU "Software\Classes\holomanga"
SectionEnd
