; AfterGlow's own steps in the installer (tauri.conf.json, installerHooks).
;
; Uninstalling puts Windows' screensaver setting back as it was before
; AfterGlow took it (src-tauri/src/scr.rs), and deletes AfterGlow.scr. Not on
; an update: the new version keeps it, and makes AfterGlow.scr afresh when it
; starts.

!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --give-back-screensaver'
    Delete "$INSTDIR\AfterGlow.scr"
  ${EndIf}
!macroend
