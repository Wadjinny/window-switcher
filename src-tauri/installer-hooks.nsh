; Additions to Tauri's NSIS installer template (see tauri.conf.json).

!macro NSIS_HOOK_PREINSTALL
  ; The template only closes a copy running from the install folder. A
  ; portable copy (releases up to 0.5.0, or a build) holds the
  ; single-instance guard, so the installed one would exit right away.
  ; The downloaded portable exe's name also matches this installer's, hence
  ; the process id filter.
  DetailPrint "Closing Window Switcher..."
  System::Call 'kernel32::GetCurrentProcessId() i .r0'
  nsExec::Exec '"$SYSDIR\taskkill.exe" /F /IM "Window Switcher.exe"'
  Pop $1
  nsExec::Exec '"$SYSDIR\taskkill.exe" /F /FI "IMAGENAME eq window-switcher*" /FI "PID ne $0"'
  Pop $1
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; "Start with Windows" together with "Run as administrator" is a scheduled
  ; task (see startup.rs). The template already removes the Run value.
  ${If} $UpdateMode <> 1
    nsExec::Exec '"$SYSDIR\schtasks.exe" /Delete /TN "Window Switcher" /F'
    Pop $1
  ${EndIf}
!macroend
