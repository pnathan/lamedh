; native_errors.asm — native-failure-to-condition plumbing (KERNEL.md
; Part VIII lists several native-failure classes a host must signal
; *a* condition for): native_throw()/fail_wrong_type(), the real thing,
; a genuine condition signaled through the exact same CATCH/
; HANDLER-CASE/ERRORSET machinery Lisp-level ERROR/THROW already use,
; not a separate, parallel failure path. Two callers use it so far:
; CAR/CDR on a non-cons/non-NIL argument (reader.asm), and calling a
; non-callable value (emit_check_callable, compiler.asm) — the latter
; used to be a separate, cruder fail_not_callable() here (a fixed
; message to stderr plus a hard exit(1), predating native_throw)
; before being switched over to the real thing too.

%include "src/tags.inc"
%include "src/fuel.inc"
%include "src/syscalls.inc"

extern catch_stack
extern fuel_leave
extern fuel_cleanup
extern fuel_report_unfenced
extern catch_stack_top
extern handler_case_tag
extern make_error
extern make_string
extern intern_symbol
extern princ_to_string

section .text

; unwind_protect_marker_tag() -> rax = the single shared interned
; symbol every UNWIND-PROTECT installs its catch-stack marker frame
; with (compile_unwind_protect, compiler.asm) — the same one-shared-
; tag trick handler_case_tag (conditions.asm) already uses, safe for
; the identical reason: native_throw's search below walks the stack
; from the top regardless, so it can recognize *any* marker frame it
; passes on the way to a real match, not just ones a specific
; UNWIND-PROTECT call site is looking for.
global unwind_protect_marker_tag
unwind_protect_marker_tag:
    mov rdi, unwind_marker_tag_name
    mov rsi, 23
    jmp intern_symbol

; invoke_thunk(rdi=tagged closure) -> rax = the closure's own return
; value, called with zero arguments. A tail call into the closure's
; own code pointer (rdi is left exactly as given — the closure's self-
; pointer for reading its own captured free variables, per this
; kernel's calling convention), so the closure's own `ret` returns
; directly to invoke_thunk's own caller. Used for UNWIND-PROTECT
; cleanup thunks, both here (native_throw, when a marker frame is
; passed during an unwind) and in compile_unwind_protect's own normal-
; completion epilogue.
global invoke_thunk
invoke_thunk:
    mov rcx, rdi
    UNTAG_PTR rcx
    mov rcx, [rcx+8]                  ; code ptr
    xor rax, rax                        ; nargs = 0
    jmp rcx

; native_throw(rdi=tag, rsi=value) — never returns. The exact same
; catch-stack search, restore, and jump compile_throw's *generated*
; code performs for a compiled `(THROW tag value)` form
; (compiler.asm), just written once as an ordinary callable host
; routine instead of re-emitted per call site — so a native routine
; (car/cdr below, so far) can signal into the *same* CATCH/HANDLER-
; CASE/ERRORSET machinery Lisp-level THROW/ERROR already use, with no
; separate, parallel failure path for native code to maintain. Frame
; layout matches compile_throw's own comment exactly: each 32-byte
; catch_stack entry is [0]=tag [8]=saved rbp [16]=saved rsp
; [24]=resume target, searched from the top for an EQ (raw pointer/
; immediate) match. Trapping (int3) on no match is the same v0 failure
; mode compile_throw's own generated code falls back to.
;
; UNWIND-PROTECT support (KERNEL.md Part VII): every frame the search
; passes without matching is now checked against
; unwind_protect_marker_tag() above; a match there is not a real catch
; target (nothing ever THROWs to it directly) but a marker
; compile_unwind_protect installed, with the cleanup closure sitting in
; frame[8] where an ordinary frame keeps its saved rbp. Passing one
; during a search fires its cleanup (invoke_thunk) right there, and
; catch_stack_top is shrunk to remove the marker *before* the call —
; not just at the end like an ordinary skipped frame — so a CATCH or
; THROW the cleanup form performs on its own can never re-observe or
; re-fire the very marker it's nested inside. v0 scope: unlike the
; reference, an error raised *by* a cleanup form here is not discarded
; — it propagates as an ordinary new native_throw search of its own,
; which can end up superseding the throw currently being processed
; (see README "KERNEL.md conformance" for the exact tradeoff and why).
global native_throw
native_throw:
    push rbx
    push r12
    push r13
    mov rbx, rdi                  ; tag to search for
    mov r12, rsi                    ; value to deliver
    mov rax, [rel catch_stack_top]    ; count remaining to search
.loop:
    test rax, rax
    jz .unmatched
    mov r13, rax
    dec r13                            ; index = count - 1 (top frame first)
    mov rcx, r13
    imul rcx, rcx, 32
    lea rdx, [rel catch_stack]
    add rdx, rcx                          ; rdx = frame_addr
    mov rcx, [rdx]                          ; rcx = this frame's tag
    cmp rcx, rbx
    je .match
    cmp rcx, FUEL_TAG
    je .leave_fence
    cmp rcx, BARRIER_TAG
    je .barrier

    push rdx                                  ; frame_addr — caller-saved,
    call unwind_protect_marker_tag              ; must survive this call
    mov r8, rax
    pop rdx
    cmp qword [rdx], r8
    jne .continue_search

    ; marker frame: shrink catch_stack_top now (permanently removing
    ; it) before firing its cleanup — see the comment above this
    ; routine for why the ordering matters.
    mov [rel catch_stack_top], r13
    cmp rbx, FUEL_TAG
    je .exhausted_cleanup
    push rbx                                    ; invoke_thunk runs
    push r12                                      ; arbitrary compiled
    push r13                                        ; Lamedh code, which
    mov rdi, [rdx+8]                                  ; this kernel's own
    call invoke_thunk                                   ; codegen never
    pop r13                                               ; promises to
    pop r12                                                 ; preserve —
    pop rbx                                                   ; stack-save
                                                                 ; rather than
                                                                 ; trust any
                                                                 ; register
.continue_search:
    mov rax, r13                            ; continue searching below this one
    jmp .loop
.leave_fence:
    ; Any other exit through a with-fuel form closes its fence: what the
    ; fence spent is subtracted from the enclosing budget (fuel.asm).
    mov [rel catch_stack_top], r13
    call fuel_leave
    jmp .continue_search
.barrier:
    ; Cleanup that runs because of exhaustion cannot leave by a throw of
    ; its own: the throw ends that cleanup and is discarded. Exhaustion
    ; of the cleanup allowance does pass, since it ends the same fence.
    cmp rbx, FUEL_TAG
    je .continue_search
    jmp .match
.exhausted_cleanup:
    cmp qword [rdx+16], 0
    jne .run_cleanup                          ; the host's own ($UNWIND)
    cmp qword [rel fuel_cleanup], 2
    je .continue_search                       ; the allowance is spent (F6)
.run_cleanup:
    mov rdi, [rdx+8]                          ; the cleanup closure
    push rbx
    push r12
    push r13
    ; The barrier frame takes the slot that the marker had.
    mov qword [rdx], BARRIER_TAG
    mov [rdx+8], rbp
    mov [rdx+16], rsp
    mov qword [rdx+24], .cleanup_done
    lea rax, [r13+1]
    mov [rel catch_stack_top], rax
    call invoke_thunk
.cleanup_done:                                ; also where a barrier match lands
    pop r13
    pop r12
    pop rbx
    mov [rel catch_stack_top], r13
    jmp .continue_search
.match:
    ; count = index + 1 (pre-bumped): resume lands in CATCH's shared
    ; epilogue, which always does its own "-1" on the way out, matching
    ; compile_throw's own comment on why this isn't a plain "= index".
    lea rax, [r13+1]
    mov [rel catch_stack_top], rax
    mov rcx, [rdx+16]                         ; saved rsp
    mov rsi, [rdx+8]                            ; saved rbp
    mov rdi, [rdx+24]                             ; resume target
    mov rsp, rcx
    mov rbp, rsi
    mov rax, r12                                    ; thrown value
    jmp rdi
.unmatched:
    cmp rbx, FUEL_TAG
    je fuel_report_unfenced                 ; a budget outside every fence
    ; No CATCH/HANDLER-CASE/ERRORSET frame matched. This used to be a
    ; bare int3 — a SIGTRAP with no text at all, indistinguishable from
    ; any other trap in the binary, so a user whose program called an
    ; undefined function, or hit a CAR on a fixnum, or signalled an
    ; ERROR nothing caught, got exit status 133 and nothing else to go
    ; on. Now: one line on stderr naming what was thrown, then a plain
    ; exit(1) — the same "uncaught error prints and exits non-zero"
    ; contract every scripting runtime has, and the reference's own
    ; batch-mode behaviour.
    mov rdi, rbx
    mov rsi, r12
    call report_unhandled_throw          ; never returns
    int3                                 ; unreachable

; prog_unwind(rdi = catch_stack_top where a PROG starts): removes the
; frames above it, for a GO or RETURN that jumps to that PROG. A fence is
; closed and a cleanup runs, as in native_throw. Keeps rax.
global prog_unwind
prog_unwind:
    cmp rdi, [rel catch_stack_top]
    jne .unwind
    ret
.unwind:
    push rbx
    push rax                                  ; on the stack: a root
    mov rbx, rdi
.next:
    mov rdx, [rel catch_stack_top]
    cmp rdx, rbx
    jbe .done
    dec rdx
    mov [rel catch_stack_top], rdx            ; before its cleanup runs
    shl rdx, 5
    lea rcx, [rel catch_stack]
    add rdx, rcx
    cmp qword [rdx], FUEL_TAG
    je .leave_fence
    push rdx
    call unwind_protect_marker_tag
    pop rdx
    cmp [rdx], rax
    jne .next
    mov rdi, [rdx+8]
    push rbx                                  ; compiled code keeps no register
    call invoke_thunk
    pop rbx
    jmp .next
.leave_fence:
    call fuel_leave
    jmp .next
.done:
    pop rax
    pop rbx
    ret

; report_unhandled_throw(rdi=tag, rsi=value) — never returns. Writes
; one diagnostic line to STDERR and exit(1)s. A value thrown to the
; shared handler_case_tag is a condition (make_error's [header]
; [message][data]) and is rendered as its message plus, when non-NIL,
; its data; anything else is a bare THROW rendered as tag and value.
; Every piece of text goes through princ_to_string (the same bytes
; PRINT would produce) so the culprit reads exactly as the user would
; see it at the REPL.
global report_unhandled_throw
report_unhandled_throw:
    push rbx
    push r12
    mov rbx, rdi                          ; tag
    mov r12, rsi                          ; value
    call handler_case_tag
    cmp rax, rbx
    jne .plain_throw

    ; --- a condition: "lamedhc: unhandled error: <message>[: <data>]" ---
    mov rsi, msg_unhandled_error
    mov rdx, msg_unhandled_error_len
    call stderr_write
    mov rax, r12
    and rax, TAG_MASK
    cmp rax, TAG_HEAPOBJ
    jne .cond_not_object                  ; not even a heap object: princ it whole
    mov rax, r12
    UNTAG_PTR rax
    cmp qword [rax], HDR_CONDITION
    jne .cond_not_object
    mov rdi, [rax+8]                      ; message
    call stderr_princ
    mov rax, r12
    UNTAG_PTR rax
    mov rdi, [rax+16]                     ; data
    cmp rdi, IMM_NIL
    je .newline
    push rdi
    mov rsi, msg_sep
    mov rdx, msg_sep_len
    call stderr_write
    pop rdi
    call stderr_princ
    jmp .newline
.cond_not_object:
    mov rdi, r12
    call stderr_princ
    jmp .newline

.plain_throw:
    ; --- "lamedhc: unhandled THROW to <tag>: <value>" ---
    mov rsi, msg_unhandled_throw
    mov rdx, msg_unhandled_throw_len
    call stderr_write
    mov rdi, rbx
    call stderr_princ
    mov rsi, msg_sep
    mov rdx, msg_sep_len
    call stderr_write
    mov rdi, r12
    call stderr_princ

.newline:
    mov rsi, msg_nl
    mov rdx, 1
    call stderr_write
    mov edi, 1
    mov eax, SYS_exit
    syscall
    int3                                  ; unreachable

; stderr_princ(rdi=tagged value) — writes PRINT's bytes for the value
; to STDERR (via princ_to_string, so the capture-buffer machinery
; print.asm uses for PRINC-TO-STRING is what renders it, not a second
; printer). Clobbers caller-saved registers.
global stderr_princ
stderr_princ:
    call princ_to_string                  ; rax = tagged HDR_STRING
    UNTAG_PTR rax
    mov rdx, [rax+8]                      ; len
    lea rsi, [rax+16]                     ; bytes
    ; fall through
; stderr_write(rsi=buf, rdx=len) — raw write(2) to STDERR, no capture
; redirection (this is diagnostic output, never PRINC-TO-STRING data).
global stderr_write
stderr_write:
    mov edi, STDERR
    mov eax, SYS_write
    syscall
    ret

; fail_wrong_type(rdi=culprit value, rsi=msg ptr, rdx=msg len) — never
; returns. Builds an ordinary two-field condition (conditions.asm's
; make_error: message = the given text, data = the culprit value
; itself) and THROWs it to the shared handler_case_tag(), exactly the
; way a Lisp-level `(ERROR message data)` already does (compile_error,
; compiler.asm) — so `(errorset '(car 5))` now genuinely catches
; something instead of segfaulting. v0 scope, narrower than the Rust
; reference on purpose: the reference's own CAR/CDR error message
; interpolates the culprit's printed representation directly into the
; text ("CAR: expected a list, got 5"); this kernel uses a fixed
; message per caller (see reader.asm's car_err_msg/cdr_err_msg) and
; relies on ERROR-DATA to expose the actual culprit value instead —
; programmatically equivalent, just not textually identical.
global fail_wrong_type
fail_wrong_type:
    push rbx
    push r12
    mov rbx, rdi                  ; culprit -> condition's data field
    mov rdi, rsi
    mov rsi, rdx
    call make_string                ; rax = message string
    mov rdi, rax
    mov rsi, rbx
    call make_error                    ; rax = condition
    mov r12, rax
    call handler_case_tag                 ; rax = shared tag
    mov rdi, rax
    mov rsi, r12
    call native_throw                        ; never returns
    ; unreachable

section .rodata
unwind_marker_tag_name: db "%UNWIND-PROTECT-MARKER%"
msg_unhandled_error: db "lamedhc: unhandled error: "
msg_unhandled_error_len: equ $ - msg_unhandled_error
msg_unhandled_throw: db "lamedhc: unhandled THROW to "
msg_unhandled_throw_len: equ $ - msg_unhandled_throw
msg_sep: db ": "
msg_sep_len: equ $ - msg_sep
msg_nl: db 10
