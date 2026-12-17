; Native GPUI Mistel installer for Windows (per-user, no administrator rights required).
;
; A first install is the usual wizard. Mistel updates itself afterwards: the app downloads and verifies the next
; setup.exe, starts it as `setup.exe /S /UPDATE=<pid of the app> /D=<install folder>` and quits. In that mode the
; installer waits for the app to end, replaces the files without a window and starts Mistel again.
Unicode True
!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"

!ifndef VERSION
  !define VERSION "0.3.0"
!endif
!ifndef BIN_DIR
  !define BIN_DIR "..\..\target\release"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "Mistel_${VERSION}_x64-setup.exe"
!endif

Name "Mistel"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Mistel"
InstallDirRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Mistel" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma

; Process id of the running Mistel that started this installer for an update; empty for a normal install.
Var UpdatePid

!define MUI_ABORTWARNING
!ifdef ICON_FILE
  !define MUI_ICON "${ICON_FILE}"
  !define MUI_UNICON "${ICON_FILE}"
!endif
!define MUI_FINISHPAGE_RUN "$INSTDIR\mistel-app.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Start Mistel"
!insertmacro MUI_PAGE_WELCOME
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipDirectoryWhenInstalled
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Mistel"

!macro REGISTER_EXT EXT PROGID DESC
  WriteRegStr HKCU "Software\Classes\.${EXT}" "" "${PROGID}"
  WriteRegStr HKCU "Software\Classes\${PROGID}" "" "${DESC}"
  WriteRegStr HKCU "Software\Classes\${PROGID}\DefaultIcon" "" "$INSTDIR\mistel-app.exe,0"
  WriteRegStr HKCU "Software\Classes\${PROGID}\shell\open\command" "" '"$INSTDIR\mistel-app.exe" "%1"'
!macroend

!macro UNREGISTER_EXT EXT PROGID
  ReadRegStr $0 HKCU "Software\Classes\.${EXT}" ""
  ${If} $0 == "${PROGID}"
    DeleteRegKey HKCU "Software\Classes\.${EXT}"
  ${EndIf}
  DeleteRegKey HKCU "Software\Classes\${PROGID}"
!macroend

Function .onInit
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/UPDATE=" $UpdatePid
  ${If} ${Errors}
    StrCpy $UpdatePid ""
  ${EndIf}
FunctionEnd

; An installed Mistel keeps its folder; the directory page is only for the first install.
Function SkipDirectoryWhenInstalled
  ReadRegStr $0 HKCU "${UNINST_KEY}" "InstallLocation"
  ${If} $0 != ""
    Abort
  ${EndIf}
FunctionEnd

; Makes $INSTDIR\$R9 replaceable. A running program keeps its file open, so writing over it fails ("Error opening
; file for writing"). With $R8 = 1 a person running the wizard is asked to close Mistel; otherwise, and for the CLI
; (an MCP server may keep it running), the file is renamed to <name>.<n>.old, which Windows allows for a running
; program; the next install or the uninstaller removes it.
Function FreeBinary
  Delete "$INSTDIR\$R9.*.old"
  IfFileExists "$INSTDIR\$R9" 0 done
  check:
    ClearErrors
    FileOpen $0 "$INSTDIR\$R9" a
    IfErrors busy
    FileClose $0
    Goto done
  busy:
    ${If} $R8 == 1
    ${AndIfNot} ${Silent}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Mistel is open. Save your work, close Mistel, then click Retry." /SD IDCANCEL IDRETRY check
      Abort "Mistel is still open."
    ${EndIf}
    System::Call 'kernel32::GetTickCount() i .r1'
    ClearErrors
    Rename "$INSTDIR\$R9" "$INSTDIR\$R9.$1.old"
    IfErrors 0 done
    Abort "$INSTDIR\$R9 is in use and cannot be replaced."
  done:
FunctionEnd

Section "Install"
  ${If} $UpdatePid != ""
    ; SYNCHRONIZE access is enough to wait for the app that started this update to quit.
    System::Call 'kernel32::OpenProcess(i 0x00100000, i 0, i $UpdatePid) p .r0'
    ${If} $0 <> 0
      System::Call 'kernel32::WaitForSingleObject(p r0, i 60000) i .r1'
      System::Call 'kernel32::CloseHandle(p r0)'
    ${EndIf}
  ${EndIf}

  SetOutPath "$INSTDIR"
  StrCpy $R9 "mistel-app.exe"
  StrCpy $R8 1
  Call FreeBinary
  StrCpy $R9 "mistel.exe"
  StrCpy $R8 0
  Call FreeBinary
  File "${BIN_DIR}\mistel-app.exe"
  File "${BIN_DIR}\mistel.exe"

  WriteUninstaller "$INSTDIR\uninstall.exe"

  Delete "$SMPROGRAMS\Mistel.lnk"
  CreateDirectory "$SMPROGRAMS\Mistel"
  CreateShortcut "$SMPROGRAMS\Mistel\Mistel.lnk" "$INSTDIR\mistel-app.exe" "" "$INSTDIR\mistel-app.exe" 0
  CreateShortcut "$SMPROGRAMS\Mistel\Uninstall Mistel.lnk" "$INSTDIR\uninstall.exe"
  ; An update does not bring back a desktop shortcut the person deleted.
  ${If} $UpdatePid == ""
  ${OrIf} ${FileExists} "$DESKTOP\Mistel.lnk"
    CreateShortcut "$DESKTOP\Mistel.lnk" "$INSTDIR\mistel-app.exe" "" "$INSTDIR\mistel-app.exe" 0
  ${EndIf}

  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "Mistel"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\mistel-app.exe,0"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "David (davdxpx)"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1

  !insertmacro REGISTER_EXT "mncf" "Mistel.mncf" "Mistel Cheat File"
  !insertmacro REGISTER_EXT "mncp" "Mistel.mncp" "Mistel Cheat Pack"
  !insertmacro REGISTER_EXT "pnk" "Mistel.pnk" "Peanuts Native Kit"
  System::Call 'shell32.dll::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'

  ${If} $UpdatePid != ""
    Exec '"$INSTDIR\mistel-app.exe"'
  ${EndIf}
SectionEnd

Section "Uninstall"
  Delete "$DESKTOP\Mistel.lnk"
  Delete "$SMPROGRAMS\Mistel.lnk"
  Delete "$SMPROGRAMS\Mistel\Mistel.lnk"
  Delete "$SMPROGRAMS\Mistel\Uninstall Mistel.lnk"
  RMDir "$SMPROGRAMS\Mistel"

  Delete "$INSTDIR\mistel-app.exe"
  Delete "$INSTDIR\mistel.exe"
  Delete /REBOOTOK "$INSTDIR\*.old"
  Delete "$INSTDIR\uninstall.exe"
  RMDir /REBOOTOK "$INSTDIR"

  !insertmacro UNREGISTER_EXT "mncf" "Mistel.mncf"
  !insertmacro UNREGISTER_EXT "mncp" "Mistel.mncp"
  !insertmacro UNREGISTER_EXT "pnk" "Mistel.pnk"

  DeleteRegKey HKCU "${UNINST_KEY}"
  System::Call 'shell32.dll::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
SectionEnd
