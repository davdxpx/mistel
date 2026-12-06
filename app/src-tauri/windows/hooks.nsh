; Hooks of the Mistel setup.exe (bundle.windows.nsis.installerHooks in tauri.conf.json).

; Tauri's uninstaller gives .mncf and .mncp their earlier file type back, but keeps the keys: an empty
; default and a "<type>_backup" value. Remove both, and the key, unless another program uses it now.
!macro MISTEL_FORGET_TYPE EXT FILECLASS
  ReadRegStr $R0 SHCTX "Software\Classes\.${EXT}" ""
  ${If} $R0 == ""
    DeleteRegValue SHCTX "Software\Classes\.${EXT}" "${FILECLASS}_backup"
    DeleteRegValue SHCTX "Software\Classes\.${EXT}" ""
    ClearErrors
    EnumRegValue $R1 SHCTX "Software\Classes\.${EXT}" 0
    ${If} $R1 == ""
      DeleteRegKey /ifempty SHCTX "Software\Classes\.${EXT}"
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  !insertmacro MISTEL_FORGET_TYPE "mncf" "Mistel cheat file"
  !insertmacro MISTEL_FORGET_TYPE "mncp" "Mistel pack"
  ; Tauri forgets the install folder ("Software\<publisher>\Mistel") only when the app data is deleted too.
  ; The MSI takes that folder as its own, so a later MSI would land in this user's folder. The app data
  ; (settings, open tabs) stays, as before.
  ${If} $UpdateMode <> 1
    DeleteRegKey SHCTX "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty SHCTX "${MANUKEY}"
  ${EndIf}
!macroend
