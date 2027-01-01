; The Windows installer: for the user who runs it, without administrator's
; rights, in the place the Tauri builds were installed to, which it replaces.
;
;   setup.exe           asks where, installs, offers to start the app
;   setup.exe /S        silently
;   setup.exe /S /R     … and starts the app again: how the app updates itself
;                       (src/updater/install.rs). The Tauri builds' updater
;                       calls it with `/P /R /UPDATE /ARGS …`; its /P, a window
;                       with a progress bar only, is taken as /S.

; Paths with `\`: NSIS on Windows finds no file behind a `/`, elsewhere it
; takes both.

Unicode true
SetCompressor /SOLID lzma
ManifestDPIAware true
RequestExecutionLevel user

!include LogicLib.nsh
!include MUI2.nsh
!include FileFunc.nsh
!include x64.nsh
!include WinVer.nsh

!define NAME "TREM-Lite"
!define TITLE "TREM Lite"
!define EXE "trem-lite.exe"
!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\${NAME}"
!define RUN "Software\Microsoft\Windows\CurrentVersion\Run"
; The app's own names (src/paths.rs, src/autostart.rs).
!define IDENTIFIER "com.exptech.trem-lite"

Name "${TITLE}"
OutFile "${SETUP}"
InstallDir "$LOCALAPPDATA\${NAME}"
InstallDirRegKey HKCU "${UNINSTALL}" "InstallLocation"
BrandingText "${TITLE} ${VERSION}"
ShowInstDetails nevershow
ShowUninstDetails nevershow

VIProductVersion "${NUMBER}"
VIAddVersionKey /LANG=0 "ProductName" "${TITLE}"
VIAddVersionKey /LANG=0 "FileDescription" "${TITLE}"
VIAddVersionKey /LANG=0 "CompanyName" "ExpTech"
VIAddVersionKey /LANG=0 "LegalCopyright" "ExpTech"
VIAddVersionKey /LANG=0 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "ProductVersion" "${VERSION}"

!define MUI_ICON "${ICONS}\icon.ico"
!define MUI_UNICON "${ICONS}\icon.ico"
!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_FUNCTION StartApp
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "TradChinese"

LangString RUNNING ${LANG_TRADCHINESE} "${TITLE} 還在執行。請從系統匣結束它，再按「重試」。"
LangString TOO_OLD ${LANG_TRADCHINESE} "${TITLE} 需要 Windows 10 以上的版本。"
LangString WRONG_ARCH ${LANG_TRADCHINESE} "這個安裝檔是給 ${ARCH} 的，這台電腦無法執行。"

Var Restart

!macro WaitForExit
  ; A running program cannot be written over. The app that called this is on
  ; its way out; anyone else is given ten seconds, then asked.
  StrCpy $R1 0
  ${DoWhile} ${FileExists} "$INSTDIR\${EXE}"
    ClearErrors
    FileOpen $R0 "$INSTDIR\${EXE}" a
    ${IfNot} ${Errors}
      FileClose $R0
      ${ExitDo}
    ${EndIf}
    Sleep 250
    IntOp $R1 $R1 + 1
    ${If} $R1 >= 40
      StrCpy $R1 0
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(RUNNING)" /SD IDCANCEL IDRETRY +2
      Abort
    ${EndIf}
  ${Loop}
!macroend

Function .onInit
  ${IfNot} ${AtLeastWin10}
    MessageBox MB_OK|MB_ICONSTOP "$(TOO_OLD)" /SD IDOK
    Abort
  ${EndIf}
  ${If} "${ARCH}" == "x64"
  ${AndIfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "$(WRONG_ARCH)" /SD IDOK
    Abort
  ${EndIf}
  ${If} "${ARCH}" == "arm64"
  ${AndIfNot} ${IsNativeARM64}
    MessageBox MB_OK|MB_ICONSTOP "$(WRONG_ARCH)" /SD IDOK
    Abort
  ${EndIf}

  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/P" $R1
  ${IfNot} ${Errors}
    SetSilent silent
  ${EndIf}
  StrCpy $Restart 0
  ClearErrors
  ${GetOptions} $R0 "/R" $R1
  ${IfNot} ${Errors}
    StrCpy $Restart 1
  ${EndIf}
FunctionEnd

Function StartApp
  ; Through the shell, so that the app is no child of the installer's.
  Exec '"$WINDIR\explorer.exe" "$INSTDIR\${EXE}"'
FunctionEnd

Section
  !insertmacro WaitForExit
  SetOutPath "$INSTDIR"
  File "/oname=${EXE}" "${PROGRAM}"
  ; What notifications are shown with (src/notify.rs).
  File "/oname=icon.png" "${ICONS}\icon.png"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  ; On the first install only: whoever deleted a shortcut does not want it back.
  ReadRegStr $R0 HKCU "${UNINSTALL}" "DisplayVersion"
  ${If} $R0 == ""
    CreateShortcut "$DESKTOP\${NAME}.lnk" "$INSTDIR\${EXE}"
  ${EndIf}
  CreateShortcut "$SMPROGRAMS\${NAME}.lnk" "$INSTDIR\${EXE}"

  WriteRegStr HKCU "${UNINSTALL}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayIcon" "$INSTDIR\${EXE}"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL}" "Publisher" "ExpTech"
  WriteRegStr HKCU "${UNINSTALL}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $R0 $R1 $R2
  WriteRegDWORD HKCU "${UNINSTALL}" "EstimatedSize" $R0
SectionEnd

Function .onInstSuccess
  ${If} ${Silent}
  ${AndIf} $Restart == 1
    Call StartApp
  ${EndIf}
FunctionEnd

; The settings and the log stay, as the Tauri builds left them.
Section Uninstall
  !insertmacro WaitForExit
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\icon.png"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${NAME}.lnk"
  Delete "$DESKTOP\${NAME}.lnk"
  DeleteRegValue HKCU "${RUN}" "${NAME}"
  DeleteRegKey HKCU "Software\Classes\AppUserModelId\${IDENTIFIER}"
  DeleteRegKey HKCU "${UNINSTALL}"
SectionEnd
