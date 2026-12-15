; Native GPUI Mistel installer for Windows (per-user, no administrator rights required).
Unicode True
!include "MUI2.nsh"
!include "LogicLib.nsh"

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

!define MUI_ABORTWARNING
!ifdef ICON_FILE
  !define MUI_ICON "${ICON_FILE}"
  !define MUI_UNICON "${ICON_FILE}"
!endif
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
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

Section "Install"
  SetOutPath "$INSTDIR"
  File "${BIN_DIR}\mistel-app.exe"
  File "${BIN_DIR}\mistel.exe"

  WriteUninstaller "$INSTDIR\uninstall.exe"

  Delete "$SMPROGRAMS\Mistel.lnk"
  CreateDirectory "$SMPROGRAMS\Mistel"
  CreateShortcut "$SMPROGRAMS\Mistel\Mistel.lnk" "$INSTDIR\mistel-app.exe" "" "$INSTDIR\mistel-app.exe" 0
  CreateShortcut "$SMPROGRAMS\Mistel\Uninstall Mistel.lnk" "$INSTDIR\uninstall.exe"
  CreateShortcut "$DESKTOP\Mistel.lnk" "$INSTDIR\mistel-app.exe" "" "$INSTDIR\mistel-app.exe" 0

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
SectionEnd

Section "Uninstall"
  Delete "$DESKTOP\Mistel.lnk"
  Delete "$SMPROGRAMS\Mistel.lnk"
  Delete "$SMPROGRAMS\Mistel\Mistel.lnk"
  Delete "$SMPROGRAMS\Mistel\Uninstall Mistel.lnk"
  RMDir "$SMPROGRAMS\Mistel"

  Delete "$INSTDIR\mistel-app.exe"
  Delete "$INSTDIR\mistel.exe"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"

  !insertmacro UNREGISTER_EXT "mncf" "Mistel.mncf"
  !insertmacro UNREGISTER_EXT "mncp" "Mistel.mncp"
  !insertmacro UNREGISTER_EXT "pnk" "Mistel.pnk"

  DeleteRegKey HKCU "${UNINST_KEY}"
  System::Call 'shell32.dll::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
SectionEnd
