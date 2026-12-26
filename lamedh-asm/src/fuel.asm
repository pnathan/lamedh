; fuel.asm: evaluation budgets (docs/fuel.md, KERNEL.md Part X).
;
; Compiled code pays for itself. Each form that a program evaluates
; starts with
;
;     sub qword [fuel_left], n
;     jns .paid
;     call [fuel_exhausted_ptr]      ; never returns
; .paid:
;
; (codegen.asm, emit_charge). With no budget armed, fuel_left holds
; FUEL_UNLIMITED, which no program can use up, so the emitted code is
; the same with and without a budget and nothing needs to be compiled
; twice.
;
; A `with-fuel` form is a fence: a record on fence_stack for the
; arithmetic and an ordinary catch frame whose tag is FUEL_TAG. The tag
; is not a Lisp value, so no program can throw to it or catch it.
; Running out is a throw to that frame. HANDLER-CASE and ERRORSET catch
; another tag, so they never see it (F4).

%include "src/tags.inc"
%include "src/fuel.inc"

extern native_throw
extern fail_wrong_type
extern catch_stack_top
extern compile_nesting_depth
extern rc_pin_depth
extern current_lambda_depth
extern current_scope
extern current_frame_depth
extern max_frame_depth
extern current_prog_ctx
extern fuel_mode
extern fuel_outer_mode

; One record per open fence: what the enclosing budget was when the
; fence opened. While cleanup runs after exhaustion, FE_GRANT is the
; allowance and FE_LEFT has already lost the exhausted grant.
%define FE_LEFT     0       ; the enclosing fuel_left
%define FE_ARMED    8       ; the enclosing fuel_armed
%define FE_SELF    16       ; the enclosing fuel_self
%define FE_CLEANUP 24       ; the enclosing fuel_cleanup
%define FE_GRANT   32       ; what this fence was given
%define FE_COMPILE 40       ; the compiler's own state (compiler_state)
%define COMPILER_CELLS 9
%define FE_SIZE    (FE_COMPILE + 8 * COMPILER_CELLS)
%define FENCE_MAX 256       ; catch_stack holds no more frames than this

%define CLEANUP_ALLOWANCE 256

section .data
align 8
global fuel_left
global fuel_exhausted_ptr
fuel_left: dq FUEL_UNLIMITED
fuel_exhausted_ptr: dq fuel_exhausted

section .bss
align 8
global fuel_armed
fuel_armed: resq 1          ; 1 while any budget limits the program
fuel_self: resq 1           ; 1 if the program armed it with kernel-fuel-set!
                            ; outside every fence (F5: it may raise that one)
global fuel_cleanup
fuel_cleanup: resq 1        ; 0 running, 1 cleanup after exhaustion,
                            ; 2 the allowance is spent as well
fence_top: resq 1
fence_stack: resb FENCE_MAX * FE_SIZE

section .rodata
; An EVAL inside the fence can run out in the middle of a compilation,
; when a macro is expanded. These cells then hold values that belong to
; the abandoned compilation, so the fence puts back its own.
compiler_state:
    dq compile_nesting_depth, rc_pin_depth, current_lambda_depth
    dq current_scope, current_frame_depth, max_frame_depth
    dq current_prog_ctx, fuel_mode, fuel_outer_mode
msg_exhausted: db "fuel exhausted (kernel step budget)"
msg_exhausted_len: equ $ - msg_exhausted
msg_budget: db "with-fuel: budget must be a non-negative integer"
msg_budget_len: equ $ - msg_budget
msg_depth: db "with-fuel: too many nested fences"
msg_depth_len: equ $ - msg_depth
msg_set: db "KERNEL-FUEL-SET!: expected a non-negative integer or nil"
msg_set_len: equ $ - msg_set
msg_widen: db "kernel-fuel-set!: cannot widen or disarm inside a fuel fence"
msg_widen_len: equ $ - msg_widen

section .text

; fence_record() -> rcx = the innermost fence's record. Requires
; fence_top > 0. Clobbers rcx only.
fence_record:
    mov rcx, [fence_top]
    dec rcx
    imul rcx, rcx, FE_SIZE
    add rcx, fence_stack
    ret

; fuel_enter(rdi=tagged budget): opens a fence (F5). The grant is
; min(B, R - floor(R/64)) with R the enclosing fuel, or B with none.
global fuel_enter
fuel_enter:
    test dil, TAG_MASK
    jnz .bad_budget
    test rdi, rdi
    js .bad_budget
    cmp qword [fence_top], FENCE_MAX
    jae .too_deep
    mov rax, rdi
    UNTAG_FIXNUM rax                       ; B
    cmp qword [fuel_armed], 0
    je .granted
    mov rdx, [fuel_left]                   ; R
    mov rcx, rdx
    shr rcx, 6
    sub rdx, rcx
    cmp rax, rdx
    jbe .granted
    mov rax, rdx
.granted:
    inc qword [fence_top]
    call fence_record
    mov rdx, [fuel_left]
    mov [rcx+FE_LEFT], rdx
    mov rdx, [fuel_armed]
    mov [rcx+FE_ARMED], rdx
    mov rdx, [fuel_self]
    mov [rcx+FE_SELF], rdx
    mov rdx, [fuel_cleanup]
    mov [rcx+FE_CLEANUP], rdx
    mov [rcx+FE_GRANT], rax
    xor edx, edx
.save:
    mov rsi, [compiler_state+rdx*8]
    mov rsi, [rsi]
    mov [rcx+FE_COMPILE+rdx*8], rsi
    inc edx
    cmp edx, COMPILER_CELLS
    jb .save
    mov [fuel_left], rax
    mov qword [fuel_armed], 1
    mov qword [fuel_self], 0
    mov qword [fuel_cleanup], 0
    ret
.bad_budget:
    mov rsi, msg_budget
    mov rdx, msg_budget_len
    call fail_wrong_type                   ; never returns
.too_deep:
    mov rsi, msg_depth
    mov rdx, msg_depth_len
    call fail_wrong_type                   ; never returns

; fuel_leave(): closes the innermost fence and subtracts what it spent
; from the enclosing budget. Fuel given up with kernel-fuel-set! counts
; as spent, because it lowered fuel_left. Preserves rax.
global fuel_leave
fuel_leave:
    call fence_record
    mov rdx, [rcx+FE_LEFT]
    cmp qword [rcx+FE_ARMED], 0
    je .restore                            ; nothing encloses it to pay
    sub rdx, [rcx+FE_GRANT]
    add rdx, [fuel_left]
.restore:
    mov [fuel_left], rdx
    mov rdx, [rcx+FE_ARMED]
    mov [fuel_armed], rdx
    mov rdx, [rcx+FE_SELF]
    mov [fuel_self], rdx
    mov rdx, [rcx+FE_CLEANUP]
    mov [fuel_cleanup], rdx
    dec qword [fence_top]
    ret

; fuel_fail(): where an exhausted fence resumes. It closes the fence and
; signals an ordinary error to the code outside (F4). Never returns.
global fuel_fail
fuel_fail:
    and rsp, -16
    call fence_record
    xor edx, edx
.restore:
    mov rsi, [compiler_state+rdx*8]
    mov rax, [rcx+FE_COMPILE+rdx*8]
    mov [rsi], rax
    inc edx
    cmp edx, COMPILER_CELLS
    jb .restore
    call fuel_leave
    mov rdi, IMM_NIL
    mov rsi, msg_exhausted
    mov rdx, msg_exhausted_len
    call fail_wrong_type                   ; never returns

; fuel_exhausted(): a charge that the budget cannot pay. Never returns.
; The first time, the grant is spent, and the cleanup forms on the way
; to the fence run on min(256, floor(K/2)), K being what the enclosing
; budget has left (F6). A second time, inside that cleanup, the
; remaining cleanup forms do not run (native_throw reads fuel_cleanup).
global fuel_exhausted
fuel_exhausted:
    and rsp, -16
    mov qword [fuel_left], 0
    cmp qword [fuel_cleanup], 0
    jne .allowance_spent
    mov qword [fuel_cleanup], 1
    mov eax, CLEANUP_ALLOWANCE
    cmp qword [fence_top], 0
    je .set_allowance                      ; a budget outside every fence
    call fence_record
    cmp qword [rcx+FE_ARMED], 0
    je .record_allowance
    mov rdx, [rcx+FE_LEFT]
    sub rdx, [rcx+FE_GRANT]                ; K
    mov [rcx+FE_LEFT], rdx
    shr rdx, 1
    cmp rdx, rax
    jae .record_allowance
    mov rax, rdx
.record_allowance:
    mov [rcx+FE_GRANT], rax
.set_allowance:
    mov [fuel_left], rax
    mov qword [fuel_self], 0               ; cleanup may not raise it
    jmp .throw
.allowance_spent:
    mov qword [fuel_cleanup], 2
.throw:
    mov rdi, FUEL_TAG
    mov rsi, IMM_NIL
    call native_throw                      ; never returns
    ; not reached

; fuel_report_unfenced(): exhaustion of a budget that no fence encloses
; reached the top of the program. Shown as the error it is there.
global fuel_report_unfenced
fuel_report_unfenced:
    mov qword [catch_stack_top], 0         ; no handler inside it may see this
    mov rcx, FUEL_UNLIMITED
    mov [fuel_left], rcx
    mov qword [fuel_armed], 0
    mov rdi, IMM_NIL
    mov rsi, msg_exhausted
    mov rdx, msg_exhausted_len
    call fail_wrong_type                   ; no frame is left: reports, exits

; fuel_charge(rax=units, unsigned): pays for host work at run time.
; Preserves every register but rcx and the flags. Returns only if paid.
global fuel_charge
fuel_charge:
    cmp qword [fuel_armed], 0
    je .paid
    mov rcx, [fuel_left]
    sub rcx, rax
    jb fuel_exhausted
    mov [fuel_left], rcx
.paid:
    ret

; fuel_charge_rest(rdi=argument count, rsi=fixed parameters): 1 unit per
; element of the list that a &REST parameter is about to receive.
global fuel_charge_rest
fuel_charge_rest:
    mov rax, rdi
    sub rax, rsi
    jmp fuel_charge

; fuel_charge_tagged(rdi=tagged count): the prelude's ($CHARGE n).
global fuel_charge_tagged
fuel_charge_tagged:
    xor eax, eax
    test rdi, rdi
    cmovg rax, rdi                         ; a charge never gives units back
    UNTAG_FIXNUM rax
    jmp fuel_charge

; fuel_charge_form(rdi=form): T(form), the price of code that enters (F9).
global fuel_charge_form
fuel_charge_form:
    cmp qword [fuel_armed], 0
    je .out
    call fuel_t
    jmp fuel_charge
.out:
    ret

; fuel_h(rdi=value) -> rax = H(value): T without what EQUAL compares by
; identity. Clobbers what fuel_t does and r11.
global fuel_h
fuel_h:
    mov r11d, 1
    jmp fuel_t.count

; fuel_t(rdi=value) -> rax = T(value): its conses, array elements, record
; fields and error fields at any depth, plus B of each string. The walk
; stops as soon as the count passes fuel_left: the charge cannot be paid
; then, and a value whose parts are shared can count far more than it
; takes in memory. Clobbers rcx, rdx, rdi, rsi, r8-r11.
global fuel_t
fuel_t:
    xor r11d, r11d                         ; 1: arrays count 0 (H)
.count:
    push rbx
    push rbp
    xor r8d, r8d                           ; the count
    mov r9, [fuel_left]
    xor r10d, r10d                         ; the arrays being walked, linked
    mov rbp, rsp                           ; .stop leaves from any depth
    call .walk
.stop:
    mov rsp, rbp
    pop rbp
    pop rbx
    mov rax, r8
    ret

.walk:                                     ; rdi = value
    mov eax, edi
    and eax, TAG_MASK
    cmp eax, TAG_CONS
    je .cons
    cmp eax, TAG_HEAPOBJ
    jne .none
    UNTAG_PTR rdi
    mov rax, [rdi]
    cmp rax, HDR_STRING
    je .string
    cmp rax, HDR_SYMBOL
    je .symbol
    cmp rax, HDR_ARRAY
    je .array
    cmp rax, HDR_TYPED_ARRAY
    je .typed_array
    cmp rax, HDR_CONDITION
    je .condition
    cmp rax, HDR_RECORD
    je .record
.none:
    ret
.cons:
    inc r8
    cmp r8, r9
    ja .stop
    UNTAG_PTR rdi
    push qword [rdi+8]
    mov rdi, [rdi]
    call .walk
    pop rdi
    jmp .walk                              ; the cdr, without recursion
.string:
    mov rax, [rdi+8]
    add rax, 31
    shr rax, 5
    add r8, rax
    ret
.symbol:
    mov rax, [rdi+8]                       ; a name of up to 32 bytes: 0
    dec rax
    js .none
    shr rax, 5
    add r8, rax
    ret
.typed_array:
    test r11d, r11d
    jnz .none
    add r8, [rdi+8]
    ret
.condition:
    lea rdx, [rdi+8]
    mov ecx, 2
    jmp .slots
.record:
    lea rdx, [rdi+24]
    mov rcx, [rdi+16]
    jmp .slots
.array:
    test r11d, r11d
    jnz .none
    ; An array found inside itself counts 0 there.
    mov rax, r10
.find:
    test rax, rax
    jz .new_array
    cmp [rax+8], rdi
    je .none
    mov rax, [rax]
    jmp .find
.new_array:
    push rdi
    push r10
    mov r10, rsp
    lea rdx, [rdi+16]
    mov rcx, [rdi+8]
    call .slots
    pop r10
    add rsp, 8
    ret
.slots:                                    ; rcx tagged words at rdx
    add r8, rcx
    cmp r8, r9
    ja .stop
.slot:
    test rcx, rcx
    jz .none
    push rcx
    push rdx
    mov rdi, [rdx]
    call .walk
    pop rdx
    pop rcx
    add rdx, 8
    dec rcx
    jmp .slot

; kernel_fuel_set(rdi=tagged count or NIL) -> the previous budget.
global kernel_fuel_set
kernel_fuel_set:
    call kernel_fuel_remaining             ; rax = previous (keeps rdi)
    cmp rdi, IMM_NIL
    je .disarm
    test dil, TAG_MASK
    jnz .bad
    test rdi, rdi
    js .bad
    UNTAG_FIXNUM rdi
    cmp qword [fuel_armed], 0
    je .arm
    cmp qword [fuel_self], 0
    jne .store
    cmp rdi, [fuel_left]
    ja .widen
.store:
    mov [fuel_left], rdi
    ret
.arm:
    mov qword [fuel_armed], 1
    mov qword [fuel_self], 1
    mov [fuel_left], rdi
    ret
.disarm:
    cmp qword [fuel_armed], 0
    je .done
    cmp qword [fuel_self], 0
    je .widen
    mov qword [fuel_armed], 0
    mov qword [fuel_self], 0
    mov rcx, FUEL_UNLIMITED
    mov [fuel_left], rcx
.done:
    ret
.bad:
    mov rsi, msg_set
    mov rdx, msg_set_len
    call fail_wrong_type                   ; never returns
.widen:
    mov rdi, IMM_NIL
    mov rsi, msg_widen
    mov rdx, msg_widen_len
    call fail_wrong_type                   ; never returns

; kernel_fuel_remaining() -> tagged count, or NIL with no budget.
; Clobbers rax only.
global kernel_fuel_remaining
kernel_fuel_remaining:
    mov eax, IMM_NIL
    cmp qword [fuel_armed], 0
    je .out
    mov rax, [fuel_left]
    TO_FIXNUM rax
.out:
    ret

; fuel_b(rdi=value) -> rax = B(value) for a string or a symbol's name,
; and 0 for anything else. Clobbers rcx only.
global fuel_b
fuel_b:
    mov eax, edi
    and eax, TAG_MASK
    cmp eax, TAG_HEAPOBJ
    jne .none
    mov rcx, rdi
    UNTAG_PTR rcx
    mov rax, [rcx]
    cmp rax, HDR_STRING
    je .text
    cmp rax, HDR_SYMBOL
    jne .none
.text:
    mov rax, [rcx+8]
    add rax, 31
    shr rax, 5
    ret
.none:
    xor eax, eax
    ret

; What the prelude calls to compute a price: tagged results.
global fuel_t_tagged
fuel_t_tagged:
    call fuel_t
    TO_FIXNUM rax
    ret
global fuel_h_tagged
fuel_h_tagged:
    call fuel_h
    TO_FIXNUM rax
    ret
global fuel_b_tagged
fuel_b_tagged:
    call fuel_b
    TO_FIXNUM rax
    ret

; --- the size prices of host routines ---
;
; A primitive whose work depends on a size has a priced entry here. Code
; that pays for sizes calls that entry, and other code calls the routine
; itself (priced_routine, used by compiler.asm). With no budget armed the
; priced entry only tests fuel_armed.

extern lisp_eq
extern string_length_tagged
extern string_append
extern substring
extern read_from_string_tagged
extern princ_to_string
extern prin1_to_string
extern print_value
extern make_array
extern make_typed_array
extern hash_code_tagged
extern intern_tagged
extern record_fields_tagged
extern error_message_tagged
extern error_of
extern make_error
extern invoke_macro
extern syscall_tagged
extern file_open
extern file_close
extern file_write
extern file_read
extern module_source_lookup_tagged
extern eval_module_source_tagged
extern port_open_input_file_tagged
extern port_open_output_file_tagged
extern port_open_append_file_tagged
extern port_open_input_bytes_tagged
extern port_output_contents_tagged
extern port_read_byte_tagged
extern port_read_bytes_tagged
extern port_write_byte_tagged
extern port_write_bytes_tagged
extern port_flush_tagged
extern port_close_tagged
extern port_seek_tagged
extern port_name_tagged
extern gc_verify
extern rc_collect
extern heap_bytes_used

%define SYSTEM_CALL 100

; ENTRY routine: the start of a priced entry. Keeps the arguments on the
; stack at [rsp] (rdi), [rsp+8] (rsi) and [rsp+16] (rdx).
%macro ENTRY 1
priced_%1:
    cmp qword [fuel_armed], 0
    je %1
    push rdx
    push rsi
    push rdi
%endmacro

; RUN routine: charges rax and continues in the routine.
%macro RUN 1
    call fuel_charge
    pop rdi
    pop rsi
    pop rdx
    jmp %1
%endmacro

; RUN_THEN routine: charges rax and calls the routine; the arguments
; stay on the stack. DONE drops them.
%macro RUN_THEN 1
    call fuel_charge
    mov rdi, [rsp]
    mov rsi, [rsp+8]
    mov rdx, [rsp+16]
    call %1
%endmacro
%macro DONE 0
    add rsp, 24
    ret
%endmacro

; C(a, b) for EQ: B(a) for two strings of one length, else 0.
ENTRY lisp_eq
    call string_bytes_or_minus
    mov rdx, rax
    mov rdi, rsi
    call string_bytes_or_minus
    cmp rax, rdx
    jne .free
    test rax, rax
    js .free
    add rax, 31
    shr rax, 5
    call fuel_charge
.free:
    pop rdi
    pop rsi
    pop rdx
    jmp lisp_eq

; string_bytes_or_minus(rdi) -> rax = byte length of a string, else -1.
; Clobbers rcx only.
string_bytes_or_minus:
    mov eax, edi
    and eax, TAG_MASK
    cmp eax, TAG_HEAPOBJ
    jne .no
    mov rcx, rdi
    UNTAG_PTR rcx
    cmp qword [rcx], HDR_STRING
    jne .no
    mov rax, [rcx+8]
    ret
.no:
    or rax, -1
    ret

; elements(rdi) -> rax = elements of an array, else 0.
elements:
    mov eax, edi
    and eax, TAG_MASK
    cmp eax, TAG_HEAPOBJ
    jne .none
    mov rcx, rdi
    UNTAG_PTR rcx
    mov rax, [rcx]
    cmp rax, HDR_ARRAY
    je .count
    cmp rax, HDR_TYPED_ARRAY
    jne .none
.count:
    mov rax, [rcx+8]
    ret
.none:
    xor eax, eax
    ret

; count_of(rdi) -> rax = a non-negative fixnum's value, else 0.
count_of:
    xor eax, eax
    test dil, TAG_MASK
    jnz .out
    test rdi, rdi
    js .out
    mov rax, rdi
    UNTAG_FIXNUM rax
.out:
    ret

; Priced by the text of the first argument.
ENTRY string_length_tagged
    call fuel_b
    RUN string_length_tagged
ENTRY substring
    call fuel_b
    RUN substring
ENTRY intern_tagged
    call fuel_b
    RUN intern_tagged

ENTRY string_append
    call string_bytes_or_minus
    mov rdx, rax
    mov rdi, rsi
    call string_bytes_or_minus
    mov rcx, rax
    or rcx, rdx
    js .free                               ; not strings: it signals
    add rax, rdx
    add rax, 31
    shr rax, 5
.price:
    RUN string_append
.free:
    xor eax, eax
    jmp .price

ENTRY read_from_string_tagged
    call fuel_b
    RUN_THEN read_from_string_tagged
    mov [rsp], rax
    mov rdi, rax
    call fuel_t
    call fuel_charge
    mov rax, [rsp]
    DONE

; T(x), then B of the text.
ENTRY princ_to_string
    call fuel_t
    RUN_THEN princ_to_string
    jmp charge_text
ENTRY prin1_to_string
    call fuel_t
    RUN_THEN prin1_to_string
charge_text:                               ; rax = the text, and the result
    mov [rsp], rax
    mov rdi, rax
    call fuel_b
    call fuel_charge
    mov rax, [rsp]
    DONE

; The text is produced once to learn its size, then printed.
ENTRY print_value
    call fuel_t
    RUN_THEN princ_to_string
    mov rdi, rax
    call fuel_b
    RUN print_value

ENTRY make_array
    call count_of
    RUN make_array
ENTRY make_typed_array
    call count_of
    add rax, 3                             ; 8 bytes per element
    shr rax, 2
    RUN make_typed_array

ENTRY hash_code_tagged
    call fuel_h
    RUN hash_code_tagged

ENTRY record_fields_tagged
    xor eax, eax
    mov ecx, edi
    and ecx, TAG_MASK
    cmp ecx, TAG_HEAPOBJ
    jne .price
    UNTAG_PTR rdi
    cmp qword [rdi], HDR_RECORD
    jne .price
    mov rax, [rdi+16]
.price:
    RUN record_fields_tagged

ENTRY error_message_tagged
    xor eax, eax
    RUN_THEN error_message_tagged
    jmp charge_text

; A message that is not a string has to be rendered: T, then B.
ENTRY error_of
    call charge_message
    xor eax, eax
    RUN error_of
ENTRY make_error
    call charge_message
    xor eax, eax
    RUN make_error

charge_message:                            ; rdi = the message
    mov eax, edi
    and eax, TAG_MASK
    cmp eax, TAG_HEAPOBJ
    jne .render
    mov rcx, rdi
    UNTAG_PTR rcx
    cmp qword [rcx], HDR_STRING
    je .out
    cmp qword [rcx], HDR_CONDITION
    je .out
.render:
    push rdi
    call fuel_t
    call fuel_charge
    mov rdi, [rsp]
    call princ_to_string
    mov rdi, rax
    call fuel_b
    call fuel_charge
    pop rdi
.out:
    ret

; APPLY: 1 per element of the argument list.
ENTRY invoke_macro
    xor eax, eax
.next:
    mov ecx, esi
    and ecx, TAG_MASK
    cmp ecx, TAG_CONS
    jne .price
    inc rax
    UNTAG_PTR rsi
    mov rsi, [rsi+8]
    jmp .next
.price:
    RUN invoke_macro

; System calls: 100, plus the data that moves.
ENTRY syscall_tagged
    call fuel_t
    add rax, SYSTEM_CALL
    RUN syscall_tagged

%macro SYSTEM_ENTRY 1                      ; the first argument may be a name
ENTRY %1
    call fuel_b
    add rax, SYSTEM_CALL
    RUN %1
%endmacro
SYSTEM_ENTRY file_open
SYSTEM_ENTRY file_close
SYSTEM_ENTRY port_open_input_file_tagged
SYSTEM_ENTRY port_open_output_file_tagged
SYSTEM_ENTRY port_open_append_file_tagged
SYSTEM_ENTRY port_flush_tagged
SYSTEM_ENTRY port_close_tagged
SYSTEM_ENTRY port_seek_tagged

ENTRY file_write
    mov rdi, rsi
    call fuel_b
    add rax, SYSTEM_CALL
    RUN file_write

; The most that may arrive is charged first, and the rest given back.
ENTRY file_read
    mov rdi, rsi
    call count_of
    add rax, 31
    shr rax, 5
    mov [rsp+16], rax
    add rax, SYSTEM_CALL
    RUN_THEN file_read
    mov [rsp], rax
    mov rdi, rax
    call fuel_b
    jmp give_back
ENTRY port_read_bytes_tagged
    mov rdi, rsi
    call count_of
    mov [rsp+16], rax
    RUN_THEN port_read_bytes_tagged
    mov [rsp], rax
    mov rdi, rax
    call elements
give_back:                                 ; rax = the price of what arrived
    sub [rsp+16], rax
    mov rax, [rsp+16]
    add [fuel_left], rax
    mov rax, [rsp]
    DONE

ENTRY port_open_input_bytes_tagged
    call elements
    RUN port_open_input_bytes_tagged
ENTRY port_write_bytes_tagged
    mov rdi, rsi
    call elements
    RUN port_write_bytes_tagged
ENTRY port_output_contents_tagged
    xor eax, eax
    RUN_THEN port_output_contents_tagged
    mov [rsp], rax
    mov rdi, rax
    call elements
    call fuel_charge
    mov rax, [rsp]
    DONE
ENTRY port_read_byte_tagged
    mov eax, 1
    RUN port_read_byte_tagged
ENTRY port_write_byte_tagged
    mov eax, 1
    RUN port_write_byte_tagged
ENTRY port_name_tagged
    xor eax, eax
    RUN_THEN port_name_tagged
    jmp charge_text

ENTRY module_source_lookup_tagged
    xor eax, eax
    RUN_THEN module_source_lookup_tagged
    mov [rsp], rax
    mov rdi, rax
    call fuel_t
    call fuel_charge
    mov rax, [rsp]
    DONE
ENTRY eval_module_source_tagged            ; its forms pay as they enter
    mov rdi, rsi
    call fuel_b
    RUN eval_module_source_tagged

; This host's own primitives that walk the heap: B of the heap in use.
%macro HEAP_ENTRY 1
ENTRY %1
    call heap_bytes_used
    UNTAG_FIXNUM rax
    shr rax, 5
    RUN %1
%endmacro
HEAP_ENTRY gc_verify
HEAP_ENTRY rc_collect

section .rodata
align 8
%macro PRICED 1
    dq %1, priced_%1
%endmacro
priced_table:
    PRICED lisp_eq
    PRICED string_length_tagged
    PRICED string_append
    PRICED substring
    PRICED read_from_string_tagged
    PRICED princ_to_string
    PRICED prin1_to_string
    PRICED print_value
    PRICED make_array
    PRICED make_typed_array
    PRICED hash_code_tagged
    PRICED intern_tagged
    PRICED record_fields_tagged
    PRICED error_message_tagged
    PRICED error_of
    PRICED make_error
    PRICED invoke_macro
    PRICED syscall_tagged
    PRICED file_open
    PRICED file_close
    PRICED file_write
    PRICED file_read
    PRICED module_source_lookup_tagged
    PRICED eval_module_source_tagged
    PRICED port_open_input_file_tagged
    PRICED port_open_output_file_tagged
    PRICED port_open_append_file_tagged
    PRICED port_open_input_bytes_tagged
    PRICED port_output_contents_tagged
    PRICED port_read_byte_tagged
    PRICED port_read_bytes_tagged
    PRICED port_write_byte_tagged
    PRICED port_write_bytes_tagged
    PRICED port_flush_tagged
    PRICED port_close_tagged
    PRICED port_seek_tagged
    PRICED port_name_tagged
    PRICED gc_verify
    PRICED rc_collect
    dq 0

section .text

; priced_routine(rsi=host routine) -> rsi = the entry that the code being
; compiled should call. Clobbers rax only.
global priced_routine
priced_routine:
    test qword [fuel_mode], FUEL_SIZES
    jz .out
    mov rax, priced_table
.next:
    cmp qword [rax], 0
    je .out
    cmp [rax], rsi
    je .found
    add rax, 16
    jmp .next
.found:
    mov rsi, [rax+8]
.out:
    ret
