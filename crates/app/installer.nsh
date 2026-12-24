; The engine keeps running after the app closes, so it has to stop before its file can change.
!macro NSIS_HOOK_PREINSTALL
  IfFileExists "$INSTDIR\lw-engine.exe" 0 +3
    ExecWait '"$INSTDIR\lw-engine.exe" quit'
    Sleep 800
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ExecWait '"$INSTDIR\lw-engine.exe" quit'
  Sleep 800
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "lw-desktop"
!macroend
