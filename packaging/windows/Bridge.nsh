; The stock Unicode NSIS stub is x86, including for x64 and ARM64 payloads.
; Pass only the validated role/name in argv. Write bounded UTF-16 fields into
; an anonymous pipe before launch, then close its writer so stdin reaches EOF.
!if ${NSIS_PTR_SIZE} != 4
  !error "Build with the standard x86-unicode NSIS stub"
!endif

Var Reply
Var ProcessStarted

!macro SendField value
    StrCpy $R0 "${value}"
    StrLen $R1 $R0
    IntOp $R1 $R1 + 1
    IntOp $R1 $R1 * 2
    System::Call 'kernel32::WriteFile(p r2, w R0, i R1, *i .R2, p 0) i.R3'
    StrCpy $R0 ""
    StrCmp $R3 0 cleanup
    StrCmp $R2 $R1 0 cleanup
!macroend

!macro Close handle
    ${If} ${handle} != 0
    ${AndIf} ${handle} != -1
        System::Call 'kernel32::CloseHandle(p ${handle})'
        StrCpy ${handle} 0
    ${EndIf}
!macroend

!macro ServiceBridge prefix
Function ${prefix}RunServiceCommand
    System::Store S
    StrCpy $Failure "$(BridgeFailed)"
    StrCpy $ProcessStarted 0
    StrCpy $Reply ""
    StrCpy $1 0
    StrCpy $2 0
    StrCpy $3 0
    StrCpy $4 0
    StrCpy $5 0
    StrCpy $6 0
    StrCpy $7 0
    StrCpy $8 0
    StrCpy $9 0

    ; SECURITY_ATTRIBUTES with bInheritHandle = TRUE. Only child ends survive.
    System::Call '*(i 12, p 0, i 1) p.r0'
    System::Call 'kernel32::CreatePipe(*p .r1, *p .r2, p r0, i 4096) i.R4'
    StrCmp $R4 0 cleanup
    System::Call 'kernel32::CreatePipe(*p .r3, *p .r4, p r0, i 4096) i.R4'
    StrCmp $R4 0 cleanup
    System::Call 'kernel32::SetHandleInformation(p r3, i 1, i 0) i.R4'
    StrCmp $R4 0 cleanup
    System::Call 'kernel32::CreateFileW(w "NUL", i 0x40000000, i 3, p r0, i 3, i 0, p 0) p.r5'
    StrCmp $5 -1 cleanup

    !if "${prefix}" == ""
        ; 255 + 128 + 255 + 3 + 512 characters and five NULs < 4096 bytes.
        !insertmacro SendField $ControlAddress
        !insertmacro SendField $ForwardName
        !insertmacro SendField $ForwardAddress
        !insertmacro SendField $Protocol
        !insertmacro SendField $Token
        StrCpy $R5 'install $Role --name=$ServiceName --setup-stdin'
    !else
        StrCpy $R5 'uninstall --name=$ServiceName --setup-role=$Role'
    !endif
    !insertmacro Close $2

    ; STARTUPINFOW: cb, reserved/desktop/title, seven display DWORDs,
    ; STARTF_USESTDHANDLES, two WORDs, lpReserved2, stdin/stdout/stderr.
    System::Call '*(i 68, p 0, p 0, p 0, i 0, i 0, i 0, i 0, i 0, i 0, i 0, i 0x100, i 0, p 0, p r1, p r4, p r5) p.r6'
    System::Call '*(p 0, p 0, i 0, i 0) p.r7'
    StrCpy $R0 "$INSTDIR\rathole-x.exe"
    StrCpy $R1 '$\"$R0$\" service $R5 --yes --color=never'
    StrCpy $R2 "$INSTDIR"
    System::Call 'kernel32::CreateProcessW(w R0, w R1, p 0, p 0, i 1, i 0x08000000, p 0, w R2, p r6, p r7) i.R4'
    StrCmp $R4 0 cleanup
    StrCpy $ProcessStarted 1
    System::Call '*$7(p .r8, p .r9)'
    !insertmacro Close $1
    !insertmacro Close $4
    !insertmacro Close $9

    ; stdout holds a single receipt of at most 2048 bytes, never the token.
    System::Call 'kernel32::WaitForSingleObject(p r8, i -1) i.R4'
    StrCmp $R4 0 0 cleanup
    System::Call 'kernel32::GetExitCodeProcess(p r8, *i .R5) i.R4'
    StrCmp $R4 0 cleanup
    System::Call 'kernel32::ReadFile(p r3, w .R0, i 2048, *i .R1, p 0) i.R4'
    StrCmp $R4 0 cleanup
    StrCpy $R1 $R0 1
    StrCpy $R2 $R0 "" 1
    ${If} $R5 == 0
    ${AndIf} $R1 == "+"
        StrCpy $Reply $R2
        StrCpy $Failure ""
    ${ElseIf} $R1 == "-"
        StrCpy $Failure $R2
    ${EndIf}
cleanup:
    !insertmacro Close $1
    !insertmacro Close $2
    !insertmacro Close $3
    !insertmacro Close $4
    !insertmacro Close $5
    !insertmacro Close $8
    !insertmacro Close $9
    System::Free $0
    System::Free $6
    System::Free $7
    System::Store L
FunctionEnd
!macroend

!insertmacro ServiceBridge ""
!insertmacro ServiceBridge "un."
