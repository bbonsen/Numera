; Installer hooks of the Windows (NSIS) installer, merged in by tauri.windows.conf.json.
; Tauri registers each file type of bundle.fileAssociations under a class named after its
; `name`, with the program's own icon; this gives each type its document icon
; (icons/documents, drawn by scripts/document-icons.py). The uninstaller removes the classes.
; Kept in step with tauri.windows.conf.json by a test in crates/numera-app/src/updates.rs.

!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr SHCTX "Software\Classes\Numera notebook\DefaultIcon" "" "$INSTDIR\documents\nmd.ico"
  WriteRegStr SHCTX "Software\Classes\Numera script\DefaultIcon" "" "$INSTDIR\documents\nm.ico"
  WriteRegStr SHCTX "Software\Classes\Numera simulation model\DefaultIcon" "" "$INSTDIR\documents\nsim.ico"
  WriteRegStr SHCTX "Software\Classes\Numera library block\DefaultIcon" "" "$INSTDIR\documents\nblock.ico"
  WriteRegStr SHCTX "Software\Classes\Functional Mock-up Unit\DefaultIcon" "" "$INSTDIR\documents\fmu.ico"
  ; tell Explorer the icons changed (SHCNE_ASSOCCHANGED)
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend
