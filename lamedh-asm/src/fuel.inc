; fuel.inc: shared by fuel.asm, codegen.asm, compiler.asm and
; native_errors.asm. See fuel.asm.

%define FUEL_UNLIMITED (1 << 62)

; Catch-stack tags that are not Lisp values: immediates no reader or
; primitive makes.
%define FUEL_TAG     ( (5 << 2) | TAG_IMMEDIATE )      ; a with-fuel frame
%define BARRIER_TAG  ( (6 << 2) | TAG_IMMEDIATE )      ; cleanup after exhaustion

; fuel_mode, a compile-time switch: what the code being compiled pays.
%define FUEL_STEPS 1        ; one unit per form evaluated
%define FUEL_SIZES 2        ; the size prices of primitives
