; Migrate installs made before the product was renamed.
!macro NSIS_HOOK_PREINSTALL
  ReadRegStr $R0 SHCTX "Software\pctimer\时区浮标" ""
  ${If} $R0 != ""
    StrCpy $INSTDIR $R0
    SetOutPath $INSTDIR
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  DeleteRegKey SHCTX "Software\Microsoft\Windows\CurrentVersion\Uninstall\时区浮标"
  DeleteRegKey SHCTX "Software\pctimer\时区浮标"
  Delete "$SMPROGRAMS\时区浮标.lnk"
  Delete "$DESKTOP\时区浮标.lnk"
!macroend
