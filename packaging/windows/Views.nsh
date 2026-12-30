; Custom pages use MUI's 300 x 140 dialog-unit client area. No MUI_UNPAGE_*
; macro is needed, so MUI_LANGUAGE may not have emitted un.onGUIInit.
!ifndef MUI_UNINSTALLER
  !insertmacro MUI_UNFUNCTION_GUIINIT
!endif

!macro ViewText key en zh
  LangString View${key} ${LANG_ENGLISH} "${en}"
  LangString View${key} ${LANG_SIMPCHINESE} "${zh}"
!macroend

!ifdef UI_PREVIEW
  !insertmacro ViewText Setup "rathole-x Setup Preview" "rathole-x 安装体验版"
  !insertmacro ViewText StepAction "Finish" "结束体验"
  !insertmacro ViewText ReviewIntro "Check the addresses and protocol. Go back to make changes or finish the preview." "请核对两处地址和转发协议。可返回修改，或结束体验。"
  !insertmacro ViewText ForwardIntro "Use a test token for this preview. For a real connection, match the forward name, protocol and token on both hosts." "体验版请使用测试令牌。正式连接时，两端的转发名、协议和令牌必须一致。"
  !insertmacro ViewText StepNote "Preview only. No service or configuration file will be created." "仅供体验，不会安装服务或创建配置文件。"
!else
  !insertmacro ViewText Setup "rathole-x Setup" "安装 rathole-x"
  !insertmacro ViewText StepAction "Install" "安装并启动"
  !insertmacro ViewText ReviewIntro "Review both addresses. Install will create one Windows service and start it automatically." "请核对隧道和转发地址。确认后将创建并启动一项 Windows 服务，随系统自动启动。"
  !insertmacro ViewText ForwardIntro "Match the forward name and protocol on the other host. For SSH, use ssh and TCP." "转发名与协议要和另一端保持一致。例如转发 SSH 时，名称可填 ssh，协议选 TCP。"
  !insertmacro ViewText StepNote "Use the same forward name, protocol and shared token on both hosts." "两端需使用相同的转发名、协议和共享令牌。"
!endif
!insertmacro ViewText Remove "Uninstall rathole-x" "卸载 rathole-x"
!insertmacro ViewText Back "< Back" "< 上一步"
!insertmacro ViewText Next "Next >" "下一步 >"
!insertmacro ViewText Review "Review >" "核对配置 >"
!insertmacro ViewText Uninstall "Uninstall" "卸载"
!insertmacro ViewText Cancel "Cancel" "取消"
!insertmacro ViewText Close "Close" "关闭"
!insertmacro ViewText SetupTitle "1 / 3   This PC and the tunnel" "1 / 3   本机角色与连接"
!insertmacro ViewText SetupIntro "Choose Server on the public host, or Client on the PC running your application." "公网机器选服务端，运行 SSH、远程桌面等应用的内网电脑选客户端。"
!insertmacro ViewText ServerRole "Accept connections from private clients on this PC." "本机接收内网客户端的连接，并对外开放转发端口。"
!insertmacro ViewText ClientRole "Connect out to the public server from this PC." "本机主动连接公网服务端，不需要公网 IP。"
!insertmacro ViewText NameHelp "Unique on this PC. Use letters, digits, hyphens or underscores." "服务名只需在本机唯一。可用英文字母、数字、连字符和下划线。"
!insertmacro ViewText ForwardTitle "2 / 3   Forward a port" "2 / 3   端口转发与令牌"
!insertmacro ViewText PublicHint "For SSH, publish port 2222 here. Limit access in your firewall." "例如从公网访问 SSH 时连接 2222 端口。请在防火墙中限制访问。"
!insertmacro ViewText TargetHint "For SSH on this PC, use 127.0.0.1:22. For Remote Desktop, use 127.0.0.1:3389." "本机 SSH 通常填 127.0.0.1:22，远程桌面通常填 127.0.0.1:3389。"
!insertmacro ViewText ReviewTitle "3 / 3   Review your settings" "3 / 3   核对配置"
!insertmacro ViewText TokenReady "Set (hidden)" "已设置（内容已隐藏）"
!insertmacro ViewText Role "This PC" "本机角色"
!insertmacro ViewText Server "Server (public relay)" "服务端（公网机）"
!insertmacro ViewText Client "Client (private host)" "客户端（内网机）"
!insertmacro ViewText Name "Service name" "服务名"
!insertmacro ViewText NameHint "Unique on this PC, e.g. relay or home" "在本机上唯一，例如 relay 或 home"
!insertmacro ViewText Listen "Tunnel listener" "隧道监听地址"
!insertmacro ViewText Connect "Server address" "服务端地址"
!insertmacro ViewText ListenHint "Clients connect to this TCP port. Choose the public forwarding port in the next step." "客户端通过此 TCP 端口连接本机。供外部用户访问的端口将在下一步设置。"
!insertmacro ViewText ConnectHint "Enter your server's public IP or hostname and tunnel port, e.g. relay.example.com:2333." "填写公网服务端的 IP 或域名和隧道端口，例如 relay.example.com:2333。"
!insertmacro ViewText Forward "Forward name" "转发名"
!insertmacro ViewText Protocol "Protocol" "协议"
!insertmacro ViewText Public "Public listener" "公网监听地址"
!insertmacro ViewText Target "Local target" "本地目标地址"
!insertmacro ViewText Token "Shared token" "共享令牌"
!insertmacro ViewText Show "Show" "显示"
!insertmacro ViewText Generate "Generate" "重新生成"
!insertmacro ViewText Copy "Copy" "复制"
!insertmacro ViewText ServerToken "Copy to the client securely." "已自动生成，可自行修改。"
!insertmacro ViewText ClientToken "Paste the token from the server." "请粘贴服务端的同一令牌。"
!insertmacro ViewText GenerateError "Could not generate a secure token. Try again or enter your own." "无法生成安全令牌。请重试或自行输入。"
!insertmacro ViewText TooLong "An entry is too long to switch roles. Shorten it first." "输入内容过长，无法切换角色。请先缩短内容。"
!insertmacro ViewText BadName "Enter a service name of 1–64 characters." "请输入 1–64 个字符的服务名。"
!insertmacro ViewText BadListen "Enter a tunnel listener such as 0.0.0.0:2333 (port 1–65535, up to 255 characters)." "请输入隧道监听地址，例如 0.0.0.0:2333（端口 1–65535，最多 255 个字符）。"
!insertmacro ViewText BadConnect "Enter the server’s tunnel address, e.g. relay.example.com:2333 (port 1–65535, up to 255 characters)." "请输入服务端隧道地址，例如 relay.example.com:2333（端口 1–65535，最多 255 个字符）。"
!insertmacro ViewText BadForward "Enter a forward name such as ssh (1–128 characters, one line)." "请输入转发名，例如 ssh（1–128 个字符，不能换行）。"
!insertmacro ViewText BadProtocol "Select TCP or UDP." "请选择 TCP 或 UDP。"
!insertmacro ViewText BadAddress "Enter a forward address as host:port or [IPv6]:port (port 1–65535, up to 255 characters)." "请按 主机:端口 或 [IPv6]:端口 输入转发地址（端口 1–65535，最多 255 个字符）。"
!insertmacro ViewText Conflict "Use a different TCP address for the public listener and the tunnel listener." "TCP 公网监听地址不能与隧道监听地址相同。"
!insertmacro ViewText BadToken "Enter a shared token (1–512 characters, one line)." "请输入共享令牌（1–512 个字符，不能换行）。"
!insertmacro ViewText Installing "Installing and starting the service…" "正在安装并启动服务…"
!insertmacro ViewText Installed "Service installed" "服务安装成功"
!insertmacro ViewText Running "The Windows service “$ServiceName” is running." "Windows 服务“$ServiceName”正在运行。"
!insertmacro ViewText Config "Configuration file" "配置文件"
!insertmacro ViewText CopyPath "Copy path" "复制路径"
!insertmacro ViewText CopyToken "Copy token" "复制令牌"
!insertmacro ViewText TokenCopied "Token copied. Clear the clipboard after pasting." "令牌已复制。粘贴后请清空剪贴板。"
!insertmacro ViewText PathCopied "Path copied." "路径已复制。"
!insertmacro ViewText CopyError "Clipboard unavailable. Try copying again." "剪贴板不可用，请重新复制。"
!insertmacro ViewText ServerNext "Copy the token before closing. Send it securely to the client along with the forward name and protocol." "关闭前请复制令牌，并通过安全渠道将令牌、转发名和协议发给客户端。"
!insertmacro ViewText ClientNext "Check that the server uses the same forward name, protocol and token. Test the public port from an authorized device." "请确认服务端使用相同的转发名、协议和令牌，然后从获准访问的设备测试公网入口。"
!insertmacro ViewText Apps "To uninstall, find this rathole-x service under Apps in Windows Settings." "如需卸载，请在 Windows 设置的“应用”中找到此 rathole-x 服务。"
!insertmacro ViewText Confirm "Uninstall this service?" "要卸载此服务吗？"
!insertmacro ViewText Scope "Only the service shown below will be removed. Other services are not affected." "仅移除下列服务，不影响其他服务。"
!insertmacro ViewText Disconnect "Uninstalling stops this service and disconnects its tunnels. If a configuration file exists, it will be backed up before it is removed." "卸载将停止此服务并断开其隧道。如果存在配置文件，会在移除前进行备份。"
!insertmacro ViewText Privacy "The backup may contain secret tokens. Keep it private." "备份可能包含令牌，请妥善保管。"
!insertmacro ViewText Removing "Stopping and removing the service…" "正在停止并移除服务…"
!insertmacro ViewText Removed "Service uninstalled" "服务已卸载"
!insertmacro ViewText Stopped "The Windows service “$ServiceName” was removed." "已移除 Windows 服务“$ServiceName”。"
!insertmacro ViewText Backup "Configuration backup" "配置备份文件"
!insertmacro ViewText NoBackup "No configuration file was found to back up." "没有可备份的配置文件。"

Var ViewDialog
Var ViewFeedback
Var ViewServer
Var ViewClient
Var ViewName
Var ViewControl
Var ViewControlLabel
Var ViewControlHint
Var ViewRoleHint
Var ViewServerVisited
Var ViewForward
Var ViewProtocol
Var ViewAddress
Var ViewAddressLabel
Var ViewAddressHint
Var ViewToken
Var ViewTokenHint
Var ViewReveal
Var ViewMask
Var ViewGenerate
!ifndef UI_PREVIEW
  Var ViewPath
!endif
Var ViewOtherName
Var ViewOtherControl
Var ViewOtherForward
Var ViewOtherProtocol
Var ViewOtherAddress
Var ViewOtherToken

; Assign even the labels: nsDialogs' automatic IDs start at 1200 and would
; otherwise collide with the stable input IDs used by GetDlgItem.
!macro ViewControl type handle id x y width height text
  ${NSD_Create${type}} ${x}u ${y}u ${width}u ${height}u "${text}"
  Pop ${handle}
  System::Call 'user32::SetWindowLongW(p ${handle}, i -12, i ${id})'
!macroend

!macro ViewPage caption title subtitle action
  ${NSD_SetText} $HWNDPARENT "$(View${caption})"
  !insertmacro MUI_HEADER_TEXT "$(View${title})" "$(View${subtitle})"
  EnableWindow $mui.Button.Back 0
  ShowWindow $mui.Button.Back 0
  ${NSD_SetText} $mui.Button.Next "$(View${action})"
  ${NSD_SetText} $mui.Button.Cancel "$(ViewCancel)"
  nsDialogs::Create 1018
  Pop $ViewDialog
  ${If} $ViewDialog == error
    SetErrorLevel 2
    Quit
  ${EndIf}
!macroend

!macro ViewNavigation
  ${NSD_SetText} $mui.Button.Back "$(ViewBack)"
  EnableWindow $mui.Button.Back 1
  ShowWindow $mui.Button.Back 5
!macroend

; Move Close into the unused Cancel slot on the success page.
!macro ViewButton
  System::Call 'user32::GetWindowRect(p $mui.Button.Cancel, @ r0)'
  System::Call 'user32::MapWindowPoints(p 0, p $HWNDPARENT, p r0, i 2)'
  System::Call '*$0(i.r1, i.r2, i.r3, i.r4)'
  IntOp $3 $3 - $1
  IntOp $4 $4 - $2
  System::Call 'user32::MoveWindow(p $mui.Button.Next, i r1, i r2, i r3, i r4, i 1)'
!macroend

!macro ViewStatus
  !insertmacro ViewControl Label $ViewFeedback 1212 0 120 300 20 ""
!macroend

!macro ViewSubmit operation message
  EnableWindow $mui.Button.Back 0
  EnableWindow $mui.Button.Next 0
  EnableWindow $mui.Button.Cancel 0
  EnableWindow $ViewDialog 0
  ${NSD_SetText} $ViewFeedback "$(View${message})"
  System::Call 'user32::RedrawWindow(p $HWNDPARENT, p 0, p 0, i 0x181)'
  Call ${operation}
  ${If} $Failure != ""
    EnableWindow $ViewDialog 1
    EnableWindow $mui.Button.Cancel 1
    EnableWindow $mui.Button.Next 1
    !if "${operation}" == "InstallService"
      EnableWindow $mui.Button.Back 1
      SendMessage $HWNDPARENT ${WM_NEXTDLGCTL} $mui.Button.Back 1
    !else
      SendMessage $HWNDPARENT ${WM_NEXTDLGCTL} $mui.Button.Cancel 1
    !endif
    ${NSD_SetText} $ViewFeedback "$Failure"
    Abort
  ${EndIf}
!macroend

; $0 holds the text, $1 indicates a secret. Transfer the history/sync
; exclusion marker BEFORE the token. Windows owns each successful transfer.
!macro ViewClipboard prefix
!ifndef UI_PREVIEW
Function ${prefix}ViewCopyPath
  Pop $0
  ${NSD_GetText} $ViewPath $0
  StrCpy $1 0
  Call ${prefix}ViewCopy
FunctionEnd
!endif

Function ${prefix}ViewCopy
  System::Call 'user32::OpenClipboard(p $HWNDPARENT) i.r2'
  StrCmp $2 0 unavailable
  System::Call 'user32::EmptyClipboard() i.r2'
  StrCmp $2 0 failed
  ${If} $1 == 1
    System::Call 'user32::RegisterClipboardFormatW(w "ExcludeClipboardContentFromMonitorProcessing") i.r2'
    StrCmp $2 0 failed
    System::Call 'kernel32::GlobalAlloc(i 0x42, p 4) p.r3'
    StrCmp $3 0 failed
    System::Call 'user32::SetClipboardData(i r2, p r3) p.r4'
    StrCmp $4 0 release
  ${EndIf}
  StrLen $2 $0
  IntOp $2 $2 + 1
  IntOp $2 $2 * 2
  System::Call 'kernel32::GlobalAlloc(i 0x42, p r2) p.r3'
  StrCmp $3 0 failed
  System::Call 'kernel32::GlobalLock(p r3) p.r4'
  StrCmp $4 0 release
  System::Call 'kernel32::lstrcpyW(p r4, w r0)'
  System::Call 'kernel32::GlobalUnlock(p r3)'
  System::Call 'user32::SetClipboardData(i 13, p r3) p.r4'
  StrCmp $4 0 release
  System::Call 'user32::CloseClipboard()'
  StrCpy $0 ""
  ${If} $1 == 1
    ${NSD_SetText} $ViewFeedback "$(ViewTokenCopied)"
  ${Else}
    ${NSD_SetText} $ViewFeedback "$(ViewPathCopied)"
  ${EndIf}
  Return
release:
  System::Call 'kernel32::GlobalFree(p r3)'
failed:
  System::Call 'user32::CloseClipboard()'
unavailable:
  StrCpy $0 ""
  ${NSD_SetText} $ViewFeedback "$(ViewCopyError)"
FunctionEnd
!macroend
!insertmacro ViewClipboard ""
!ifndef UI_PREVIEW
  !insertmacro ViewClipboard "un."
!endif

Function ViewMaskToken
  ${NSD_Uncheck} $ViewReveal
  ${NSD_Edit_SetPasswordChar} $ViewToken $ViewMask
  System::Call 'user32::InvalidateRect(p $ViewToken, p 0, i 1)'
FunctionEnd

Function ViewToggleToken
  Pop $0
  ${NSD_GetState} $ViewReveal $0
  ${If} $0 == ${BST_CHECKED}
    ${NSD_Edit_SetPasswordChar} $ViewToken 0
    System::Call 'user32::InvalidateRect(p $ViewToken, p 0, i 1)'
  ${Else}
    Call ViewMaskToken
  ${EndIf}
FunctionEnd

Function ViewGenerateToken
  Pop $0
  ${If} $Role != server
    Return
  ${EndIf}
  Call ViewMaskToken
  ; BCRYPT_USE_SYSTEM_PREFERRED_RNG, then single-line Base64 of 32 bytes.
  System::Call 'bcrypt::BCryptGenRandom(p 0, @ r0, i 32, i 2) i.r1'
  ${If} $1 == 0
    System::Call 'crypt32::CryptBinaryToStringW(p r0, i 32, i 0x40000001, w .r1, *i 45) i.r2'
    System::Call 'ntdll::RtlZeroMemory(p r0, i 32)'
    ${If} $2 == 1
      System::Call 'user32::SetWindowTextW(p $ViewToken, w r1)'
      StrCpy $1 ""
      Return
    ${EndIf}
  ${EndIf}
  ${NSD_SetText} $ViewFeedback "$(ViewGenerateError)"
FunctionEnd

Function ViewDescribeRole
  ${If} $Role == server
    ${NSD_SetText} $ViewRoleHint "$(ViewServerRole)"
    ${NSD_SetText} $ViewControlLabel "$(ViewListen)"
    ${NSD_SetText} $ViewControlHint "$(ViewListenHint)"
    ${NSD_Edit_SetCueBannerText} $ViewControl 1 "0.0.0.0:2333"
  ${Else}
    ${NSD_SetText} $ViewRoleHint "$(ViewClientRole)"
    ${NSD_SetText} $ViewControlLabel "$(ViewConnect)"
    ${NSD_SetText} $ViewControlHint "$(ViewConnectHint)"
    ${NSD_Edit_SetCueBannerText} $ViewControl 1 "relay.example.com:2333"
  ${EndIf}
FunctionEnd

; The forward page no longer exists when switching roles. Swap its stored
; draft, never populate the client with the server's generated token.
!macro SwapDraft value other
  StrCpy $0 ${value}
  StrCpy ${value} ${other}
  StrCpy ${other} $0
!macroend

!macro ViewSwap field draft
  ${NSD_GetText} ${field} $0
  StrCpy $1 ${draft}
  StrCpy ${draft} $0
  System::Call 'user32::SetWindowTextW(p ${field}, w r1)'
!macroend

Function ViewChangeRole
  Pop $0
  ${If} $0 == $ViewServer
    StrCmp $Role server done
  ${Else}
    StrCmp $Role client done
  ${EndIf}
  ; WM_SETTEXT, unlike typing, can bypass EM_SETLIMITTEXT. Never put an
  ; oversized value through an NSIS register, even to switch drafts.
  !macro ViewCheckDraft field
    SendMessage ${field} ${WM_GETTEXTLENGTH} 0 0 $1
    ${If} $1 >= ${NSIS_MAX_STRLEN}
      ${NSD_SetFocus} ${field}
      Goto tooLong
    ${EndIf}
  !macroend
  !insertmacro ViewCheckDraft $ViewName
  !insertmacro ViewCheckDraft $ViewControl
  ${If} $0 == $ViewServer
    StrCpy $Role server
  ${Else}
    StrCpy $Role client
  ${EndIf}
  !insertmacro ViewSwap $ViewName $ViewOtherName
  !insertmacro ViewSwap $ViewControl $ViewOtherControl
  !insertmacro SwapDraft $ForwardName $ViewOtherForward
  !insertmacro SwapDraft $ForwardAddress $ViewOtherAddress
  !insertmacro SwapDraft $Protocol $ViewOtherProtocol
  !insertmacro SwapDraft $Token $ViewOtherToken
  StrCpy $0 ""
  Call ViewDescribeRole
  ${NSD_SetText} $ViewFeedback ""
  Return
tooLong:
  ${If} $Role == server
    ${NSD_Check} $ViewServer
    ${NSD_Uncheck} $ViewClient
  ${Else}
    ${NSD_Uncheck} $ViewServer
    ${NSD_Check} $ViewClient
  ${EndIf}
  ${NSD_SetText} $ViewFeedback "$(ViewTooLong)"
done:
FunctionEnd

Function ViewChanged
  ; EN_CHANGE can be delivered synchronously inside SetWindowTextW.
  Pop $9
  ${NSD_SetText} $ViewFeedback ""
FunctionEnd

!macro ViewInput field
  ; Retain oversized drafts for correction instead of silently truncating
  ; them to a different valid name or token at the semantic length limit.
  ${NSD_Edit_SetTextLimit} ${field} 1000
  ${NSD_OnChange} ${field} ViewChanged
!macroend

Function SetupPage
  !insertmacro ViewPage Setup SetupTitle SetupIntro Next
  !insertmacro ViewControl Label $0 1300 0 6 65 10 "$(ViewRole)"
  !insertmacro ViewControl FirstRadioButton $ViewServer 1202 68 4 112 12 "$(ViewServer)"
  !insertmacro ViewControl AdditionalRadioButton $ViewClient 1203 184 4 116 12 "$(ViewClient)"
  ${If} $Role == server
    ${NSD_Check} $ViewServer
  ${Else}
    ${NSD_Check} $ViewClient
  ${EndIf}
  ${NSD_OnClick} $ViewServer ViewChangeRole
  ${NSD_OnClick} $ViewClient ViewChangeRole
  !insertmacro ViewControl Label $ViewRoleHint 1309 68 19 232 18 ""
  !insertmacro ViewControl Label $0 1301 0 44 65 11 "$(ViewName)"
  !insertmacro ViewControl Text $ViewName 1201 68 41 232 14 "$ServiceName"
  ${NSD_AddStyle} $ViewName ${WS_GROUP}
  ${NSD_Edit_SetCueBannerText} $ViewName 1 "$(ViewNameHint)"
  !insertmacro ViewControl Label $0 1310 68 58 232 18 "$(ViewNameHelp)"
  !insertmacro ViewControl Label $ViewControlLabel 1302 0 84 65 11 ""
  !insertmacro ViewControl Text $ViewControl 1204 68 81 232 14 "$ControlAddress"
  !insertmacro ViewControl Label $ViewControlHint 1303 68 98 232 21 ""
  !insertmacro ViewStatus
  !insertmacro ViewInput $ViewName
  !insertmacro ViewInput $ViewControl
  Call ViewDescribeRole
  ${NSD_SetFocus} $ViewName
  nsDialogs::Show
FunctionEnd

Function ViewRememberForward
  ${NSD_GetText} $ViewForward $ForwardName
  ${NSD_GetText} $ViewAddress $ForwardAddress
  ${NSD_GetText} $ViewToken $Token
  ${NSD_CB_GetSelectionIndex} $ViewProtocol $0
  ${If} $0 == 1
    StrCpy $Protocol udp
  ${Else}
    StrCpy $Protocol tcp
  ${EndIf}
FunctionEnd

Function ForwardPage
  !insertmacro ViewPage Setup ForwardTitle ForwardIntro Review
  !insertmacro ViewNavigation
  !insertmacro ViewControl Label $0 1304 0 6 65 11 "$(ViewForward)"
  !insertmacro ViewControl Text $ViewForward 1205 68 3 112 14 "$ForwardName"
  !insertmacro ViewControl Label $0 1305 190 6 43 11 "$(ViewProtocol)"
  !insertmacro ViewControl DropList $ViewProtocol 1206 235 3 65 50 ""
  ${NSD_CB_AddString} $ViewProtocol "TCP"
  ${NSD_CB_AddString} $ViewProtocol "UDP"
  ${If} $Protocol == udp
    SendMessage $ViewProtocol ${CB_SETCURSEL} 1 0
  ${Else}
    SendMessage $ViewProtocol ${CB_SETCURSEL} 0 0
  ${EndIf}
  !insertmacro ViewControl Label $ViewAddressLabel 1306 0 34 65 11 ""
  !insertmacro ViewControl Text $ViewAddress 1207 68 31 232 14 "$ForwardAddress"
  !insertmacro ViewControl Label $ViewAddressHint 1311 68 48 232 21 ""
  !insertmacro ViewControl Label $0 1307 0 77 65 11 "$(ViewToken)"
  !insertmacro ViewControl Password $ViewToken 1208 68 74 187 14 "$Token"
  SendMessage $ViewToken ${EM_GETPASSWORDCHAR} 0 0 $ViewMask
  !insertmacro ViewControl CheckBox $ViewReveal 1209 260 74 40 14 "$(ViewShow)"
  ${NSD_OnClick} $ViewReveal ViewToggleToken
  !insertmacro ViewControl Label $ViewTokenHint 1308 68 94 137 21 ""
  !insertmacro ViewControl Button $0 1211 207 91 37 14 "$(ViewCopy)"
  ${NSD_OnClick} $0 ViewCopyEditingToken
  !insertmacro ViewStatus
  !insertmacro ViewInput $ViewForward
  !insertmacro ViewInput $ViewAddress
  !insertmacro ViewInput $ViewToken
  ${NSD_OnChange} $ViewProtocol ViewChanged
  ${If} $Role == server
    ${NSD_SetText} $ViewAddressLabel "$(ViewPublic)"
    ${NSD_SetText} $ViewAddressHint "$(ViewPublicHint)"
    ${NSD_SetText} $ViewTokenHint "$(ViewServerToken)"
    !insertmacro ViewControl Button $ViewGenerate 1210 247 91 53 14 "$(ViewGenerate)"
    ${NSD_OnClick} $ViewGenerate ViewGenerateToken
    ${If} $ViewServerVisited != 1
      StrCpy $ViewServerVisited 1
      Push $ViewGenerate
      Call ViewGenerateToken
    ${EndIf}
  ${Else}
    ${NSD_SetText} $ViewAddressLabel "$(ViewTarget)"
    ${NSD_SetText} $ViewAddressHint "$(ViewTargetHint)"
    ${NSD_SetText} $ViewTokenHint "$(ViewClientToken)"
  ${EndIf}
  GetFunctionAddress $0 ViewRememberForward
  nsDialogs::OnBack $0
  ${NSD_SetFocus} $ViewForward
  nsDialogs::Show
FunctionEnd

; Validate $0 without trimming or resolving it. Accept DNS names, IPv4 and
; bracketed IPv6. Only a listener may use an unspecified IP address.
Function ViewCheckAddress
  StrLen $1 $0
separator:
  IntOp $1 $1 - 1
  ${If} $1 <= 0
    Return
  ${EndIf}
  StrCpy $2 $0 1 $1
  StrCmp $2 ":" 0 separator
  IntOp $2 $1 + 1
  StrCpy $2 $0 "" $2
  StrCpy $0 $0 $1
  StrLen $1 $2
  ${If} $1 > 5
    Return
  ${EndIf}
  System::Call 'shlwapi::StrSpnW(w r2, w "0123456789") i.r3'
  StrCmp $3 $1 0 invalid
  System::Call 'shlwapi::StrToIntW(w r2) i.r3'
  ${If} $3 < 1
  ${OrIf} $3 > 65535
    Return
  ${EndIf}

  StrCpy $1 $0 1
  ${If} $1 == "["
    StrCpy $1 $0 1 -1
    StrCmp $1 "]" 0 invalid
    StrCpy $0 $0 -1 1
    System::Call 'ws2_32::InetPtonW(i 23, w r0, @ r2) i.r1'
    StrCmp $1 1 0 invalid
    System::Call '*$2(i.r3, i.r4, i.r5, i.r6)'
    IntOp $3 $3 | $4
    IntOp $3 $3 | $5
    IntOp $3 $3 | $6
  ${Else}
    System::Call 'ws2_32::InetPtonW(i 2, w r0, @ r2) i.r1'
    ${If} $1 == 1
      System::Call '*$2(i.r3)'
    ${Else}
      ; IDN_USE_STD3_ASCII_RULES checks the DNS label syntax. Do not let
      ; malformed dotted IPv4 fall through as a numeric hostname.
      System::Call 'normaliz::IdnToAscii(i 2, w r0, i -1, w .r2, i 256) i.r1'
      StrCmp $1 0 invalid
      IntOp $1 $1 - 1
      System::Call 'shlwapi::StrSpnW(w r2, w "0123456789.") i.r3'
      StrCmp $1 $3 invalid valid
    ${EndIf}
  ${EndIf}
  ${If} $Role == client
  ${AndIf} $3 == 0
    Return
  ${EndIf}
valid:
  StrCpy $Failure ""
invalid:
FunctionEnd

; Preserve punctuation and significant whitespace, including quotes. Pass
; data as registers, never as part of the System plug-in's call syntax.
Function ViewCheckLine
  StrLen $1 $0
  System::Call 'shlwapi::StrCSpnW(w r0, w "$\r$\n") i.r2'
  StrCmp $1 $2 0 done
  System::Call 'shlwapi::StrSpnW(w r0, w " $\t　") i.r2'
  StrCmp $1 $2 done
  StrCpy $Failure ""
done:
FunctionEnd

Function ViewReadToken
  StrCpy $Failure "$(ViewBadToken)"
  SendMessage $ViewToken ${WM_GETTEXTLENGTH} 0 0 $1
  ${If} $1 <= 512
    ${NSD_GetText} $ViewToken $0
    Call ViewCheckLine
    StrCpy $Token $0
    StrCpy $0 ""
  ${EndIf}
FunctionEnd

Function ViewCopyEditingToken
  Pop $0
  Call ViewReadToken
  ${If} $Failure != ""
    ${NSD_SetText} $ViewFeedback "$Failure"
    StrCpy $Token ""
    Return
  ${EndIf}
  StrCpy $0 $Token
  StrCpy $Token ""
  StrCpy $1 1
  Call ViewCopy
FunctionEnd

Function ViewCopyInstalledToken
  Pop $0
  StrCpy $0 $Token
  StrCpy $1 1
  Call ViewCopy
FunctionEnd

!macro ViewRead field value limit
  StrCpy $R9 ${field}
  SendMessage ${field} ${WM_GETTEXTLENGTH} 0 0 $1
  ${If} $1 == 0
  ${OrIf} $1 > ${limit}
    Goto invalid
  ${EndIf}
  ${NSD_GetText} ${field} ${value}
!macroend

Function SetupLeave
  StrCpy $Failure "$(ViewBadName)"
  !insertmacro ViewRead $ViewName $ServiceName 64
  Call ValidateName
  StrCpy $R9 $ViewName
  StrCmp $Failure "" 0 invalid

  ${If} $Role == server
    StrCpy $Failure "$(ViewBadListen)"
  ${Else}
    StrCpy $Failure "$(ViewBadConnect)"
  ${EndIf}
  !insertmacro ViewRead $ViewControl $ControlAddress 255
  StrCpy $0 $ControlAddress
  Call ViewCheckAddress
  StrCmp $Failure "" 0 invalid
  Return
invalid:
  ${NSD_SetText} $ViewFeedback "$Failure"
  ${NSD_SetFocus} $R9
  ${NSD_Edit_SetSel} $R9 0 -1
  Abort
FunctionEnd

Function ForwardLeave
  Call ViewMaskToken
  StrCpy $Failure "$(ViewBadForward)"
  !insertmacro ViewRead $ViewForward $ForwardName 128
  StrCpy $0 $ForwardName
  Call ViewCheckLine
  StrCmp $Failure "" 0 invalid
  ${NSD_CB_GetSelectionIndex} $ViewProtocol $0
  ${If} $0 == 0
    StrCpy $Protocol tcp
  ${ElseIf} $0 == 1
    StrCpy $Protocol udp
  ${Else}
    ${NSD_SetFocus} $ViewProtocol
    ${NSD_SetText} $ViewFeedback "$(ViewBadProtocol)"
    Abort
  ${EndIf}

  StrCpy $Failure "$(ViewBadAddress)"
  !insertmacro ViewRead $ViewAddress $ForwardAddress 255
  StrCpy $0 $ForwardAddress
  Call ViewCheckAddress
  StrCmp $Failure "" 0 invalid
  ${If} $Role == server
  ${AndIf} $Protocol == tcp
  ${AndIf} $ControlAddress == $ForwardAddress
    StrCpy $Failure "$(ViewConflict)"
    Goto invalid
  ${EndIf}
  StrCpy $R9 $ViewToken
  Call ViewReadToken
  StrCmp $Failure "" 0 invalid
  Return
invalid:
  StrCpy $Token ""
  ${NSD_SetText} $ViewFeedback "$Failure"
  ${NSD_SetFocus} $R9
  ${NSD_Edit_SetSel} $R9 0 -1
  Abort
FunctionEnd

; Review shows public settings only. Never put the token in a label, a
; read-only text control or the clipboard without an explicit copy action.
!macro ReviewRow id y label value
  !insertmacro ViewControl Label $0 13${id} 0 ${y} 65 11 "${label}"
  !insertmacro ViewControl Text $0 12${id} 68 ${y} 232 13 "${value}"
  ${NSD_Edit_SetReadOnly} $0 1
!macroend

Function ReviewPage
  !insertmacro ViewPage Setup ReviewTitle ReviewIntro StepAction
  !insertmacro ViewNavigation
  ${If} $Role == server
    StrCpy $1 "$(ViewServer)"
    StrCpy $2 "$(ViewListen)"
    StrCpy $3 "$(ViewPublic)"
  ${Else}
    StrCpy $1 "$(ViewClient)"
    StrCpy $2 "$(ViewConnect)"
    StrCpy $3 "$(ViewTarget)"
  ${EndIf}
  ${If} $Protocol == udp
    StrCpy $4 "UDP"
  ${Else}
    StrCpy $4 "TCP"
  ${EndIf}
  !insertmacro ReviewRow 40 1 "$(ViewName)" "$ServiceName   ·   $1"
  !insertmacro ReviewRow 41 19 "$2" "$ControlAddress"
  !insertmacro ReviewRow 42 37 "$(ViewForward)" "$ForwardName   ·   $4"
  !insertmacro ReviewRow 43 55 "$3" "$ForwardAddress"
  !insertmacro ReviewRow 44 73 "$(ViewConfig)" "$APPDATA\rathole-x\$ServiceName.toml"
  !insertmacro ViewControl Label $0 1345 0 96 65 11 "$(ViewToken)"
  !insertmacro ViewControl Label $0 1245 68 96 146 11 "$(ViewTokenReady)"
  ${If} $Role == server
    !insertmacro ViewControl Button $0 1221 223 92 77 15 "$(ViewCopyToken)"
    ${NSD_OnClick} $0 ViewCopyInstalledToken
  ${EndIf}
  !insertmacro ViewStatus
  ${NSD_SetText} $ViewFeedback "$(ViewStepNote)"
  nsDialogs::Show
FunctionEnd

!ifndef UI_PREVIEW
Function ReviewLeave
  !insertmacro ViewSubmit InstallService Installing
  StrCpy $ViewOtherToken ""
  ${If} $Role == client
    StrCpy $Token ""
  ${EndIf}
FunctionEnd
!endif

!macro ViewResult caption title subtitle
  !insertmacro ViewPage ${caption} ${title} ${subtitle} Close
  EnableWindow $mui.Button.Cancel 0
  ShowWindow $mui.Button.Cancel 0
  !insertmacro ViewButton
  SendMessage $HWNDPARENT 0x401 1 0 ; DM_SETDEFID
  SendMessage $HWNDPARENT ${WM_NEXTDLGCTL} $mui.Button.Next 1
  !insertmacro ViewStatus
!macroend

!macro ViewFile label path callback
  !insertmacro ViewControl Label $0 1300 0 4 300 10 "$(View${label})"
  !insertmacro ViewControl Text $ViewPath 1220 0 17 236 14 "${path}"
  ${NSD_Edit_SetReadOnly} $ViewPath 1
  !insertmacro ViewControl Button $0 1222 240 17 60 14 "$(ViewCopyPath)"
  ${NSD_OnClick} $0 ${callback}
!macroend

!ifndef UI_PREVIEW
Function InstalledPage
  !insertmacro ViewResult Setup Installed Running
  !insertmacro ViewFile Config $ConfigPath ViewCopyPath
  ${If} $Role == server
    !insertmacro ViewControl Label $0 1301 0 43 300 22 "$(ViewServerNext)"
    !insertmacro ViewControl Button $0 1221 0 68 70 15 "$(ViewCopyToken)"
    ${NSD_OnClick} $0 ViewCopyInstalledToken
  ${Else}
    !insertmacro ViewControl Label $0 1301 0 43 300 30 "$(ViewClientNext)"
  ${EndIf}
  !insertmacro ViewControl Label $0 1302 0 94 300 22 "$(ViewApps)"
  nsDialogs::Show
  StrCpy $Token ""
FunctionEnd
!endif

Function un.ConfirmPage
  !insertmacro ViewPage Remove Confirm Scope Uninstall
  !insertmacro ViewControl Label $0 1300 0 6 300 10 "$(ViewName)"
  !insertmacro ViewControl Text $0 1230 0 19 300 14 "$ServiceName"
  ${NSD_Edit_SetReadOnly} $0 1
  !insertmacro ViewControl Label $0 1301 0 46 300 30 "$(ViewDisconnect)"
  !insertmacro ViewControl Label $0 1302 0 83 300 22 "$(ViewPrivacy)"
  !insertmacro ViewStatus
  ; Enter must not authorize a removal from the read-only confirmation.
  SendMessage $HWNDPARENT 0x401 2 0 ; DM_SETDEFID = IDCANCEL
  SendMessage $HWNDPARENT ${WM_NEXTDLGCTL} $mui.Button.Cancel 1
  nsDialogs::Show
FunctionEnd

Function un.ConfirmLeave
  !insertmacro ViewSubmit un.RemoveService Removing
FunctionEnd

!ifndef UI_PREVIEW
Function un.RemovedPage
  !insertmacro ViewResult Remove Removed Stopped
  ${If} $BackupPath == ""
    !insertmacro ViewControl Label $0 1300 0 6 300 20 "$(ViewNoBackup)"
  ${Else}
    !insertmacro ViewFile Backup $BackupPath un.ViewCopyPath
    !insertmacro ViewControl Label $0 1301 0 45 300 22 "$(ViewPrivacy)"
  ${EndIf}
  nsDialogs::Show
FunctionEnd
!endif
