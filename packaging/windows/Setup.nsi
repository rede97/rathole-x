Unicode true
Name "rathole-x"
OutFile "${OUTPUT}"
ManifestDPIAware true
CRCCheck force
SetCompressor /SOLID lzma
SetCompressorDictSize 16
SetOverwrite off
BrandingText "rathole-x"
!ifdef UI_PREVIEW
  RequestExecutionLevel user
!else
  RequestExecutionLevel admin
!endif

!include MUI2.nsh
!include x64.nsh
!define MUI_UNINSTALLER
!define MUI_DISABLE_INSERT_LANGUAGE_AFTER_PAGES_WARNING
!define Key "Software\Microsoft\Windows\CurrentVersion\Uninstall\rathole-x-$ServiceName"

Var ServiceName
Var Role
Var ControlAddress
Var ForwardName
Var Protocol
Var ForwardAddress
Var Token
Var Failure
Var ProgramsRoot
!ifndef UI_PREVIEW
  Var ConfigPath
  Var BackupPath
  Var Shortcut
  Var LockHandle
!endif

; Page callbacks execute the transaction, keeping errors on the editable page.
; NSIS requires both sections even for a wizard with only custom pages.
Page custom SetupPage SetupLeave
Page custom ForwardPage ForwardLeave
!ifdef UI_PREVIEW
  Page custom ReviewPage
!else
  Page custom ReviewPage ReviewLeave
  Page custom InstalledPage
!endif
UninstPage custom un.ConfirmPage un.ConfirmLeave
!ifndef UI_PREVIEW
  UninstPage custom un.RemovedPage
!endif
!pragma warning disable 8000
Section
SectionEnd
Section "Uninstall"
SectionEnd

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "SimpChinese"
SetFont /LANG=${LANG_ENGLISH} "Segoe UI" 9
SetFont /LANG=${LANG_SIMPCHINESE} "Microsoft YaHei UI" 9
!macro Text key en zh
  LangString ${key} ${LANG_ENGLISH} "${en}"
  LangString ${key} ${LANG_SIMPCHINESE} "${zh}"
!macroend
!insertmacro Text InvalidName "Use letters, digits, - or _. Avoid version and Windows device names." "请使用英文字母、数字、- 或 _，避开 version 和 Windows 设备名。"
!ifndef UI_PREVIEW
!insertmacro Text Duplicate "This service name or config already exists. Choose another name." "服务名或配置已存在，请更换服务名。"
!insertmacro Text BridgeFailed "No valid reply from rathole-x. Check the package and Windows architecture." "未收到有效的程序响应。请检查安装包和 Windows 架构是否匹配。"
!insertmacro Text UninstallLink "Uninstall rathole-x ($ServiceName)" "卸载 rathole-x ($ServiceName)"
!insertmacro Text Busy "Another setup is running or Program Files is not writable." "另一个安装程序正在运行，或无法写入程序目录。"
!insertmacro Text PublishFailed "Could not create the program files or uninstall entry." "无法创建程序文件或卸载入口。"
!insertmacro Text UnknownInstall "Could not verify the installation. No files or services were removed." "无法验证安装信息，未删除文件或服务。"
!insertmacro Text CleanupFailed "Service removed. Check remaining program files. Backup: $BackupPath" "服务已移除。请检查残留程序文件。配置备份：$BackupPath"
!else
  !insertmacro Text Preview "Preview only. No service changes are allowed." "这是预览版本，不允许更改系统服务。"
!endif

!include Views.nsh
!ifndef UI_PREVIEW
  !include Bridge.nsh
!endif

!macro Initialize
  ; No silent install or uninstall: confirmation is mandatory.
  ${If} ${Silent}
    SetErrorLevel 2
    Quit
  ${EndIf}
  SetShellVarContext all
  ${If} ${RunningX64}
    SetRegView 64
    StrCpy $ProgramsRoot "$PROGRAMFILES64"
  ${Else}
    StrCpy $ProgramsRoot "$PROGRAMFILES"
  ${EndIf}
  StrCpy $LANGUAGE ${LANG_ENGLISH}
  !ifdef PREVIEW_LANG
    !if "${PREVIEW_LANG}" == "zh"
      StrCpy $LANGUAGE ${LANG_SIMPCHINESE}
    !endif
  !else
    System::Call 'kernel32::GetUserDefaultUILanguage() i.r0'
    IntOp $0 $0 & 0x3ff
    ${If} $0 == 4
      StrCpy $LANGUAGE ${LANG_SIMPCHINESE}
    ${EndIf}
  !endif
!macroend

!macro NameValidator prefix
Function ${prefix}ValidateName
  StrCpy $Failure "$(InvalidName)"
  StrLen $0 $ServiceName
  ${If} $0 < 1
  ${OrIf} $0 > 64
    Return
  ${EndIf}
  StrCpy $1 $ServiceName
  System::Call 'shlwapi::StrSpnW(w r1, w "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-") i.r2'
  StrCmp $2 $0 0 invalid
  StrCmp $ServiceName "version" invalid
  StrCmp $ServiceName "CON" invalid
  StrCmp $ServiceName "AUX" invalid
  StrCmp $ServiceName "PRN" invalid
  StrCmp $ServiceName "NUL" invalid
  ${If} $0 == 4
    StrCpy $1 $ServiceName 3
    ${If} $1 == "COM"
    ${OrIf} $1 == "LPT"
      StrCpy $1 $ServiceName 1 3
      System::Call 'shlwapi::StrSpnW(w r1, w "123456789") i.r2'
      StrCmp $2 1 invalid
    ${EndIf}
  ${EndIf}
  StrCpy $Failure ""
invalid:
FunctionEnd
!macroend
!insertmacro NameValidator ""

Function .onInit
  !insertmacro Initialize
  StrCpy $Role server
  StrCpy $ControlAddress "0.0.0.0:2333"
  StrCpy $ForwardName ssh
  StrCpy $Protocol tcp
  StrCpy $ForwardAddress "0.0.0.0:2222"
  StrCpy $ViewOtherForward ssh
  StrCpy $ViewOtherProtocol tcp
  StrCpy $ViewOtherAddress "127.0.0.1:22"
  !ifdef UI_PREVIEW
    ; Preview has no service bridge. NSIS cleans its private extraction
    ; directory on exit; never put files alongside a downloaded preview.
    InitPluginsDir
    SetOutPath "$PLUGINSDIR"
    File /oname=rathole-x.exe "${CLI}"
    WriteUninstaller "$PLUGINSDIR\Uninstall.exe"
    SetOutPath "$EXEDIR"
  !endif
FunctionEnd

!ifdef UI_PREVIEW
Function un.onInit
  !insertmacro Initialize
  StrCpy $ServiceName "home"
FunctionEnd
Function un.RemoveService
  StrCpy $Failure "$(Preview)"
FunctionEnd
!else

!insertmacro NameValidator "un."

; A machine-wide lock in a protected location serializes GUI transactions.
; DELETE_ON_CLOSE also releases it if the wizard terminates unexpectedly.
!macro Lock
  StrCpy $0 "$ProgramsRoot\rathole-x-setup.lock"
  System::Call 'kernel32::CreateFileW(w r0, i 0x40000000, i 0, p 0, i 1, i 0x04000000, p 0) p.r0'
  ${If} $0 == -1
    StrCpy $Failure "$(Busy)"
    Return
  ${EndIf}
  StrCpy $LockHandle $0
!macroend

!macro Unlock
  System::Call 'kernel32::CloseHandle(p $LockHandle)'
!macroend

; Only an explicit ERROR_SERVICE_DOES_NOT_EXIST means absent. A stopped
; service with a missing config is still owned by its original installation.
Function CheckServiceAbsent
  System::Call 'advapi32::OpenSCManagerW(p 0, p 0, i 1) p.r0'
  StrCmp $0 0 done
  StrCpy $1 "rathole-x-$Role-$ServiceName"
  System::Call 'advapi32::OpenServiceW(p r0, w r1, i 4) p.r2 ?e'
  Pop $3
  System::Call 'advapi32::CloseServiceHandle(p r0)'
  StrCpy $0 0
  ${If} $2 != 0
    System::Call 'advapi32::CloseServiceHandle(p r2)'
  ${ElseIf} $3 == 1060
    StrCpy $0 1
  ${EndIf}
done:
FunctionEnd

Function InstallService
  Call ValidateName
  StrCmp $Failure "" 0 done
  !insertmacro Lock
  StrCpy $Failure "$(Duplicate)"
  StrCpy $INSTDIR "$ProgramsRoot\rathole-x-$ServiceName"
  StrCpy $Shortcut "$SMPROGRAMS\$(UninstallLink).lnk"
  IfFileExists "$Shortcut" unlock
  IfFileExists "$APPDATA\rathole-x\$ServiceName.toml" unlock
  Call CheckServiceAbsent
  StrCmp $0 1 0 unlock
  StrCpy $0 "${Key}"
  System::Call 'advapi32::RegOpenKeyExW(p 0x80000002, w r0, i 0, i 0x20119, *p .r1) i.r2'
  ${If} $2 == 0
    System::Call 'advapi32::RegCloseKey(p r1)'
    Goto unlock
  ${EndIf}
  StrCmp $2 2 0 unlock
  ; Never use an existing directory or reparse point, even if it looks empty.
  StrCpy $0 $INSTDIR
  System::Call 'kernel32::CreateDirectoryW(w r0, p 0) i.r1'
  StrCmp $1 0 unlock
  StrCpy $Failure "$(PublishFailed)"
  ClearErrors
  SetOutPath "$INSTDIR"
  File /oname=rathole-x.exe "${CLI}"
  File /oname=LICENSE "..\..\LICENSE"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  SetOutPath "$ProgramsRoot"
  IfErrors removeFiles
  CreateShortCut "$Shortcut" "$INSTDIR\Uninstall.exe"
  IfErrors removeFiles
  WriteRegStr HKLM "${Key}" "DisplayName" "rathole-x ($ServiceName)"
  WriteRegStr HKLM "${Key}" "UninstallString" '$\"$INSTDIR\Uninstall.exe$\"'
  WriteRegStr HKLM "${Key}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${Key}" "DisplayIcon" "$INSTDIR\Uninstall.exe,0"
  WriteRegStr HKLM "${Key}" "Role" "$Role"
  WriteRegStr HKLM "${Key}" "Shortcut" "$Shortcut"
  WriteRegDWORD HKLM "${Key}" "NoModify" 1
  WriteRegDWORD HKLM "${Key}" "NoRepair" 1
  IfErrors rollback
  Call RunServiceCommand
  ${If} $Failure == ""
    StrCpy $ConfigPath $Reply
    Goto unlock
  ${EndIf}
  ; A lost reply is not proof that installation failed. Preserve the
  ; uninstaller unless SCM confirms the registration is absent.
  ${If} $ProcessStarted == 1
    Call CheckServiceAbsent
    StrCmp $0 1 0 unlock
  ${EndIf}
rollback:
  DeleteRegKey HKLM "${Key}"
  Delete "$Shortcut"
removeFiles:
  Delete "$INSTDIR\Uninstall.exe"
  Delete "$INSTDIR\rathole-x.exe"
  Delete "$INSTDIR\LICENSE"
  RMDir "$INSTDIR"
unlock:
  !insertmacro Unlock
done:
FunctionEnd

; Never accept a name, an executable, or a deletion path from argv. NSIS
; runs its built-in uninstaller from a temporary copy, retaining $INSTDIR.
Function un.Identify
  StrLen $0 "$ProgramsRoot\rathole-x-"
  StrCpy $ServiceName $INSTDIR "" $0
  Call un.ValidateName
  StrCmp $Failure "" 0 invalid
  StrCmp $INSTDIR "$ProgramsRoot\rathole-x-$ServiceName" 0 invalid
  ReadRegStr $0 HKLM "${Key}" "InstallLocation"
  StrCmp $0 $INSTDIR 0 invalid
  ReadRegStr $0 HKLM "${Key}" "UninstallString"
  StrCmp $0 '$\"$INSTDIR\Uninstall.exe$\"' 0 invalid
  ReadRegStr $Role HKLM "${Key}" "Role"
  StrCmp $Role "client" roleOK
  StrCmp $Role "server" 0 invalid
roleOK:
  ReadRegStr $Shortcut HKLM "${Key}" "Shortcut"
  StrCmp $Shortcut "$SMPROGRAMS\Uninstall rathole-x ($ServiceName).lnk" shortcutOK
  StrCmp $Shortcut "$SMPROGRAMS\卸载 rathole-x ($ServiceName).lnk" 0 invalid
shortcutOK:
  StrCpy $0 $INSTDIR
  System::Call 'kernel32::GetFileAttributesW(w r0) i.r1'
  IntOp $1 $1 & 0x400
  StrCmp $1 0 0 invalid
  StrCpy $0 "$INSTDIR\rathole-x.exe"
  System::Call 'kernel32::GetFileAttributesW(w r0) i.r1'
  IntOp $1 $1 & 0x410
  StrCmp $1 0 0 invalid
  StrCpy $Failure ""
  Return
invalid:
  StrCpy $Failure "$(UnknownInstall)"
FunctionEnd

Function un.onInit
  !insertmacro Initialize
  Call un.Identify
  ${If} $Failure != ""
    MessageBox MB_OK|MB_ICONSTOP "$Failure"
    Abort
  ${EndIf}
FunctionEnd

Function un.RemoveService
  !insertmacro Lock
  StrCpy $R8 $Role
  Call un.Identify
  StrCmp $Failure "" 0 unlock
  StrCpy $Failure "$(UnknownInstall)"
  StrCmp $Role $R8 0 unlock
  SetOutPath "$ProgramsRoot"
  Call un.RunServiceCommand
  StrCmp $Failure "" 0 unlock
  StrCpy $BackupPath $Reply
  ClearErrors
  Delete "$Shortcut"
  Delete "$INSTDIR\rathole-x.exe"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\Uninstall.exe"
  DeleteRegKey HKLM "${Key}"
  ${If} ${Errors}
    StrCpy $Failure "$(CleanupFailed)"
  ${EndIf}
  ; Leave unrelated files alone, even if the directory is no longer empty.
  RMDir "$INSTDIR"
unlock:
  !insertmacro Unlock
FunctionEnd
!endif
