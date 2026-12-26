; rsrar NSIS Windows Setup shell integration page & uninstall cleanup (UTF-8 with BOM).

!macro RsrarAssocExt EXT
  WriteRegStr HKCU "Software\Classes\.${EXT}" "" "dev.rsrar.archive"
  WriteRegStr HKCU "Software\Classes\.${EXT}\OpenWithProgids" "dev.rsrar.archive" ""
!macroend

!macro RsrarMenuExt EXT EXTRACT_LABEL
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.${EXT}\shell\rsrar.extract" "" "${EXTRACT_LABEL}"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.${EXT}\shell\rsrar.extract" "Icon" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\",0"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.${EXT}\shell\rsrar.extract\command" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\" --quick-extract $\"%1$\""
!macroend

!macro RsrarUnmenuExt EXT
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.${EXT}\shell\rsrar.extract"
!macroend

!macro NSIS_HOOK_PREFINISHPAGE
  !include nsDialogs.nsh
  !include LogicLib.nsh
  !include WinMessages.nsh

  Var RsrarOptDialog
  Var RsrarOptIntro
  Var RsrarChkAssoc
  Var RsrarChkMenu
  Var RsrarChkPath
  Var RsrarChkAutostart
  Var RsrarStateAssoc
  Var RsrarStateMenu
  Var RsrarStatePath
  Var RsrarStateAutostart

  Page custom RsrarOptionsCreate RsrarOptionsLeave

  Function RsrarOptionsCreate
    ${If} $PassiveMode = 1
    ${OrIf} ${Silent}
    ${OrIf} $UpdateMode = 1
      Abort
    ${EndIf}

    ${If} $LANGUAGE == 1049
      !insertmacro MUI_HEADER_TEXT "Интеграция с Windows" "Настройте открытие архивов, контекстное меню Проводника и CLI."
    ${Else}
      !insertmacro MUI_HEADER_TEXT "Windows Integration" "Configure default archive associations, Explorer context menus, and CLI."
    ${EndIf}

    nsDialogs::Create 1018
    Pop $RsrarOptDialog
    ${If} $RsrarOptDialog == error
      Abort
    ${EndIf}

    ${If} $LANGUAGE == 1049
      ${NSD_CreateLabel} 0 0 100% 22u "Выберите параметры интеграции rsrar с системой (их можно в любой момент изменить в Настройках -> Система):"
      Pop $RsrarOptIntro

      ${NSD_CreateCheckbox} 0 28u 100% 14u "Открывать архивы в rsrar по умолчанию (.rar, .7z, .zip, .tar.zst, .rsrar, .iso и др.)"
      Pop $RsrarChkAssoc
      ${NSD_Check} $RsrarChkAssoc

      ${NSD_CreateCheckbox} 0 48u 100% 14u "Добавить «Распаковать через rsrar» и «Открыть в rsrar» в контекстное меню Проводника"
      Pop $RsrarChkMenu
      ${NSD_Check} $RsrarChkMenu

      ${NSD_CreateCheckbox} 0 68u 100% 14u "Добавить консольную утилиту rsrar в пользовательский PATH"
      Pop $RsrarChkPath
      ${NSD_Check} $RsrarChkPath

      ${NSD_CreateCheckbox} 0 88u 100% 14u "Запускать rsrar при входе в Windows"
      Pop $RsrarChkAutostart
    ${Else}
      ${NSD_CreateLabel} 0 0 100% 22u "Select how rsrar integrates with Windows (you can change these anytime in Settings -> System):"
      Pop $RsrarOptIntro

      ${NSD_CreateCheckbox} 0 28u 100% 14u "Set rsrar as default app for archives (.rar, .7z, .zip, .tar.zst, .rsrar, .iso, ...)"
      Pop $RsrarChkAssoc
      ${NSD_Check} $RsrarChkAssoc

      ${NSD_CreateCheckbox} 0 48u 100% 14u "Add 'Extract with rsrar' and 'Open in rsrar' to Windows Explorer context menu"
      Pop $RsrarChkMenu
      ${NSD_Check} $RsrarChkMenu

      ${NSD_CreateCheckbox} 0 68u 100% 14u "Add rsrar command-line utility to user PATH"
      Pop $RsrarChkPath
      ${NSD_Check} $RsrarChkPath

      ${NSD_CreateCheckbox} 0 88u 100% 14u "Launch rsrar at Windows sign-in"
      Pop $RsrarChkAutostart
    ${EndIf}

    nsDialogs::Show
  FunctionEnd

  Function RsrarOptionsLeave
    ${NSD_GetState} $RsrarChkAssoc $RsrarStateAssoc
    ${NSD_GetState} $RsrarChkMenu $RsrarStateMenu
    ${NSD_GetState} $RsrarChkPath $RsrarStatePath
    ${NSD_GetState} $RsrarChkAutostart $RsrarStateAutostart

    ${If} $RsrarStateAssoc == ${BST_CHECKED}
      WriteRegStr HKCU "Software\Classes\dev.rsrar.archive" "" "rsrar Archive"
      WriteRegStr HKCU "Software\Classes\dev.rsrar.archive\DefaultIcon" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\",0"
      WriteRegStr HKCU "Software\Classes\dev.rsrar.archive\shell\open\command" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\" $\"%1$\""
      !insertmacro RsrarAssocExt "rsrar"
      !insertmacro RsrarAssocExt "rar"
      !insertmacro RsrarAssocExt "7z"
      !insertmacro RsrarAssocExt "zip"
      !insertmacro RsrarAssocExt "tar"
      !insertmacro RsrarAssocExt "gz"
      !insertmacro RsrarAssocExt "tgz"
      !insertmacro RsrarAssocExt "zst"
      !insertmacro RsrarAssocExt "tzst"
      !insertmacro RsrarAssocExt "xz"
      !insertmacro RsrarAssocExt "txz"
      !insertmacro RsrarAssocExt "bz2"
      !insertmacro RsrarAssocExt "tbz2"
      !insertmacro RsrarAssocExt "lz4"
      !insertmacro RsrarAssocExt "br"
      !insertmacro RsrarAssocExt "iso"
      !insertmacro RsrarAssocExt "udf"
      !insertmacro RsrarAssocExt "wim"
      !insertmacro RsrarAssocExt "cab"
      !insertmacro RsrarAssocExt "deb"
      !insertmacro RsrarAssocExt "rpm"
      !insertmacro RsrarAssocExt "001"
    ${EndIf}

    ${If} $RsrarStateMenu == ${BST_CHECKED}
      ${If} $LANGUAGE == 1049
        StrCpy $0 "Распаковать через rsrar"
        StrCpy $1 "Открыть в rsrar"
      ${Else}
        StrCpy $0 "Extract with rsrar"
        StrCpy $1 "Open in rsrar"
      ${EndIf}
      !insertmacro RsrarMenuExt "rsrar" "$0"
      !insertmacro RsrarMenuExt "rar" "$0"
      !insertmacro RsrarMenuExt "7z" "$0"
      !insertmacro RsrarMenuExt "zip" "$0"
      !insertmacro RsrarMenuExt "tar" "$0"
      !insertmacro RsrarMenuExt "gz" "$0"
      !insertmacro RsrarMenuExt "tgz" "$0"
      !insertmacro RsrarMenuExt "zst" "$0"
      !insertmacro RsrarMenuExt "tzst" "$0"
      !insertmacro RsrarMenuExt "xz" "$0"
      !insertmacro RsrarMenuExt "txz" "$0"
      !insertmacro RsrarMenuExt "bz2" "$0"
      !insertmacro RsrarMenuExt "tbz2" "$0"
      !insertmacro RsrarMenuExt "lz4" "$0"
      !insertmacro RsrarMenuExt "br" "$0"
      !insertmacro RsrarMenuExt "iso" "$0"
      !insertmacro RsrarMenuExt "udf" "$0"
      !insertmacro RsrarMenuExt "wim" "$0"
      !insertmacro RsrarMenuExt "cab" "$0"
      WriteRegStr HKCU "Software\Classes\*\shell\rsrar.open" "" "$1"
      WriteRegStr HKCU "Software\Classes\*\shell\rsrar.open" "Icon" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\",0"
      WriteRegStr HKCU "Software\Classes\*\shell\rsrar.open\command" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\" $\"%1$\""
    ${EndIf}

    ${If} $RsrarStatePath == ${BST_CHECKED}
      ReadRegStr $0 HKCU "Environment" "Path"
      ${If} $0 == ""
        WriteRegExpandStr HKCU "Environment" "Path" "$INSTDIR"
      ${Else}
        ${StrLoc} $1 $0 "$INSTDIR" ">"
        ${If} $1 == ""
          WriteRegExpandStr HKCU "Environment" "Path" "$0;$INSTDIR"
        ${EndIf}
      ${EndIf}
      SendMessage ${HWND_BROADCAST} ${WM_WININICHANGE} 0 "STR:Environment" /TIMEOUT=500
    ${EndIf}

    ${If} $RsrarStateAutostart == ${BST_CHECKED}
      WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "rsrar" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\""
    ${EndIf}

    System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  FunctionEnd
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegKey HKCU "Software\Classes\dev.rsrar.archive"
    DeleteRegKey HKCU "Software\Classes\*\shell\rsrar.open"
    !insertmacro RsrarUnmenuExt "rsrar"
    !insertmacro RsrarUnmenuExt "rar"
    !insertmacro RsrarUnmenuExt "7z"
    !insertmacro RsrarUnmenuExt "zip"
    !insertmacro RsrarUnmenuExt "tar"
    !insertmacro RsrarUnmenuExt "gz"
    !insertmacro RsrarUnmenuExt "tgz"
    !insertmacro RsrarUnmenuExt "zst"
    !insertmacro RsrarUnmenuExt "tzst"
    !insertmacro RsrarUnmenuExt "xz"
    !insertmacro RsrarUnmenuExt "txz"
    !insertmacro RsrarUnmenuExt "bz2"
    !insertmacro RsrarUnmenuExt "tbz2"
    !insertmacro RsrarUnmenuExt "lz4"
    !insertmacro RsrarUnmenuExt "br"
    !insertmacro RsrarUnmenuExt "iso"
    !insertmacro RsrarUnmenuExt "udf"
    !insertmacro RsrarUnmenuExt "wim"
    !insertmacro RsrarUnmenuExt "cab"
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "rsrar"
    System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  ${EndIf}
!macroend
