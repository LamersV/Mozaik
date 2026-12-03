; Ganchos do instalador NSIS do Mozaik (o Tauri inclui este arquivo via bundle.windows.nsis.installerHooks).
; A associação .mzk -> Mozaik.exe é criada pelo próprio Tauri (bundle.fileAssociations); aqui só
; trocamos o ícone dos arquivos .mzk pelo ícone de documento e avisamos o Explorer para redesenhar.

!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr SHCTX "Software\Classes\Mozaik.Projeto\DefaultIcon" "" "$INSTDIR\mzk.ico"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend
