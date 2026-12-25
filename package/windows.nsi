Unicode true
Name "Tama"
OutFile "${SETUP}"
Icon "tama.ico"
UninstallIcon "tama.ico"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\Tama"
SetCompressor /SOLID lzma
AutoCloseWindow true
ShowInstDetails nevershow
ShowUninstDetails nevershow
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

!define ENTRY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Tama"
!define LOGIN "Software\Microsoft\Windows\CurrentVersion"
!define OWN "$LOCALAPPDATA\Tama Agent"

!macro RemoveProgram
  again:
  ClearErrors
  Delete "$INSTDIR\Tama.exe"
  IfErrors 0 removed
  MessageBox MB_RETRYCANCEL "Tama is running. Choose Quit in its menu, then try again." /SD IDCANCEL IDRETRY again
  SetErrorLevel 1
  Quit
  removed:
!macroend

Section
  !insertmacro RemoveProgram
  SetOutPath "$INSTDIR"
  File "/oname=Tama.exe" "${PROGRAM}"
  File "licences.txt"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Tama.lnk" "$INSTDIR\Tama.exe"
  WriteRegStr HKCU "${ENTRY}" "DisplayName" "Tama"
  WriteRegStr HKCU "${ENTRY}" "DisplayIcon" "$INSTDIR\Tama.exe"
  WriteRegStr HKCU "${ENTRY}" "Publisher" "Tama"
  WriteRegStr HKCU "${ENTRY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${ENTRY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${ENTRY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${ENTRY}" "NoModify" 1
  WriteRegDWORD HKCU "${ENTRY}" "NoRepair" 1
SectionEnd

Function .onInstSuccess
  IfSilent silent
  Exec '"$INSTDIR\Tama.exe"'
  silent:
FunctionEnd

Section "Uninstall"
  !insertmacro RemoveProgram
  IfFileExists "${OWN}\*.*" 0 kept
  MessageBox MB_YESNO|MB_DEFBUTTON2 "Remove Tama's connection and sign-ins too?" /SD IDNO IDNO kept
  nsExec::Exec '"$SYSDIR\cmd.exe" /c rd /s /q "${OWN}\programs\claude" "${OWN}\programs\codex" "${OWN}\programs\grok"'
  Pop $0
  RMDir "${OWN}\programs"
  Delete "${OWN}\connection.json"
  Delete "${OWN}\sessions-of"
  Delete "${OWN}\running.lock"
  RMDir "${OWN}"
  IfFileExists "${OWN}\*.*" 0 kept
  MessageBox MB_OK "Some files are still in ${OWN}."
  kept:
  RMDir /r "$INSTDIR\.tama-update"
  Delete "$INSTDIR\licences.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Tama.lnk"
  DeleteRegValue HKCU "${LOGIN}\Run" "Tama"
  DeleteRegValue HKCU "${LOGIN}\Explorer\StartupApproved\Run" "Tama"
  DeleteRegKey HKCU "${ENTRY}"
SectionEnd
