; library.lisp — macros that are Lisp in the reference as well
; (lib/12-control.lisp, lib/21-cl-compat.lisp), loaded after prelude.lisp.
;
; Unlike the prelude, this file pays for its steps like any program
; (docs/fuel.md): whoever causes an expansion pays for the expander's
; work and for the size of the expansion, and the expansion pays when it
; runs. The bodies follow the reference form by form where they can,
; because their steps are part of the price.

(DEFMACRO WHEN (TEST &REST BODY)
  (LIST (QUOTE IF) TEST (CONS (QUOTE PROGN) BODY) NIL))

(DEFMACRO UNLESS (TEST &REST BODY)
  (LIST (QUOTE IF) TEST NIL (CONS (QUOTE PROGN) BODY)))

; FORMAT — every example in ../examples/*/main.lisp uses this (README
; Roadmap). A DEFMACRO, not a function: its control string is a literal
; (self-evaluating) argument, so the macro transformer receives the
; actual string value directly as unevaluated syntax and can walk its
; bytes with STRING-REF at macro-expansion (compile) time, splitting it
; into literal runs (each becoming a PRINT of that substring) and `~a`
; directives (each becoming a PRINT of the corresponding, still-
; unevaluated, argument form) — the expansion is an ordinary PROGN of
; PRINT/NEWLINE calls, run once the expansion is itself compiled and
; executed, not built by any runtime variadic mechanism.
;
; v0 scope, honestly narrow rather than silently wrong: only `~a` and
; `~%` are recognized (every other directive's `~` and the following
; character are copied through literally — including `~~`, which is
; therefore not an escape for a literal tilde yet); the STREAM operand
; is accepted but ignored — `(format t ...)` and `(format nil ...)`
; currently behave identically, always writing to stdout, so
; `(format nil ...)`'s "return a string instead" behavior is not yet
; implemented (PRINC-TO-STRING/STRING-APPEND exist and could build one,
; a natural next step); and running out of ARGS before the control
; string's own `~a` count runs out prints `()` for the missing ones
; (CAR of NIL is NIL, not an error, so this degrades rather than
; crashing) instead of signaling anything.
; NOT (< a b) rather than (>= a b): this kernel's compile_binop only
; ever grew "+ - * < =" (see README "What's compiled") — there is no
; native >, >=, or <=.
(DEFUN $FORMAT-FIND-TILDE (CTRL I)
  (IF (NOT (< I (STRING-LENGTH CTRL)))
      I
      (IF (= (STRING-REF CTRL I) 126)
          I
          ($FORMAT-FIND-TILDE CTRL (+ I 1)))))

(DEFUN $FORMAT-BUILD (CTRL IDX ARGS ACC)
  (IF (NOT (< IDX (STRING-LENGTH CTRL)))
      ACC
      (IF (NOT (= (STRING-REF CTRL IDX) 126))
          (LET ((NEXT ($FORMAT-FIND-TILDE CTRL IDX)))
            ($FORMAT-BUILD CTRL NEXT ARGS
              (CONS (LIST (QUOTE PRINT) (SUBSTRING CTRL IDX NEXT)) ACC)))
          (IF (NOT (< (+ IDX 1) (STRING-LENGTH CTRL)))
              ACC
              (IF (= (STRING-REF CTRL (+ IDX 1)) 97)
                  ($FORMAT-BUILD CTRL (+ IDX 2) (CDR ARGS)
                    (CONS (LIST (QUOTE PRINT) (CAR ARGS)) ACC))
                  (IF (= (STRING-REF CTRL (+ IDX 1)) 37)
                      ($FORMAT-BUILD CTRL (+ IDX 2) ARGS
                        (CONS (LIST (QUOTE NEWLINE)) ACC))
                      ($FORMAT-BUILD CTRL (+ IDX 2) ARGS ACC)))))))

(DEFMACRO FORMAT (STREAM CTRL &REST ARGS)
  (CONS (QUOTE PROGN) (REVERSE ($FORMAT-BUILD CTRL 0 ARGS (QUOTE ())))))

; DOTIMES — (dotimes (var count [result]) body...). COUNT is evaluated
; once, into a variable that GENSYM names at each expansion, so nested
; loops cannot collide. RESULT, when given, is evaluated with VAR bound to
; COUNT; otherwise the value is NIL. The reference also rebinds VAR in each
; round when BODY makes a closure; closures here capture values, so they
; need no such binding.
(DEFMACRO DOTIMES (SPEC &REST BODY)
  (LET ((VAR (CAR SPEC))
        (COUNT-FORM (CAR (CDR SPEC)))
        (RESULT (CDR (CDR SPEC)))
        (N (GENSYM)))
    (LIST (QUOTE LET) (LIST (LIST N COUNT-FORM))
          (CONS (QUOTE FOR) (CONS (LIST VAR 0 (LIST (QUOTE -) N 1)) BODY))
          (IF RESULT
              (LIST (QUOTE LET) (LIST (LIST VAR N)) (CAR RESULT))
              NIL))))

; DOLIST — (dolist (var list [result]) body...). LIST is evaluated
; once; VAR gets a fresh binding per element; RESULT, when given, is
; evaluated with VAR bound to NIL, as in the reference; otherwise NIL.
; $NOT is the prelude's own NOT: the loop must not call a program's.
(DEFMACRO DOLIST (SPEC &REST BODY)
  (LET ((VAR (CAR SPEC))
        (LST (CAR (CDR SPEC)))
        (RESULT (CDR (CDR SPEC)))
        (TAIL (GENSYM)))
    (LIST (QUOTE LET) (LIST (LIST TAIL LST))
          (LIST (QUOTE WHILE) (LIST (QUOTE $NOT) (LIST (QUOTE NULL) TAIL))
                (CONS (QUOTE LET)
                      (CONS (LIST (LIST VAR (LIST (QUOTE CAR) TAIL)))
                            (IF BODY BODY (LIST NIL))))
                (LIST (QUOTE SETQ) TAIL (LIST (QUOTE CDR) TAIL)))
          (IF RESULT
              (LIST (QUOTE LET) (LIST (LIST VAR NIL)) (CAR RESULT))
              NIL))))

; SETF / PUSH / INCF — the reference's lib/21-cl-compat.lisp places,
; minus the defstruct-accessor convention (no SET-name! mutators here):
; a symbol, (GETHASH table key), and (FETCH|AREF|ELT array i). As in
; the reference, PUSH/INCF mention PLACE twice, so its subforms must be
; side-effect-free. Each form returns the value stored.
(DEFUN $CADR (X) (CAR (CDR X)))
(DEFUN $CDDR (X) (CDR (CDR X)))
(DEFUN $CADDR (X) (CAR (CDR (CDR X))))
(DEFUN $SETF-HASH-STORE (TABLE KEY VALUE) (SETHASH TABLE KEY VALUE) VALUE)
(DEFUN $SETF-EXPAND-1 (PLACE VALUE)
  (COND ((SYMBOLP PLACE) (LIST (QUOTE SETQ) PLACE VALUE))
        ((CONSP PLACE)
         (LET ((HEAD (CAR PLACE)))
           (COND ((EQ HEAD (QUOTE GETHASH))
                  (LIST (QUOTE $SETF-HASH-STORE) ($CADR PLACE) ($CADDR PLACE) VALUE))
                 ((OR (EQ HEAD (QUOTE FETCH)) (EQ HEAD (QUOTE AREF)))
                  (LIST (QUOTE STORE) ($CADR PLACE) ($CADDR PLACE) VALUE))
                 ((EQ HEAD (QUOTE ELT))
                  (LIST (QUOTE STORE) ($CADR PLACE) ($CADDR PLACE) VALUE))
                 (T (ERROR "setf: unsupported place" PLACE)))))
        (T (ERROR "setf: unsupported place" PLACE))))
(DEFUN $SETF-EXPAND (PAIRS)
  (COND ((NULL PAIRS) NIL)
        ((NULL (CDR PAIRS)) (ERROR "setf: odd number of arguments"))
        ((NULL ($CDDR PAIRS)) ($SETF-EXPAND-1 (CAR PAIRS) ($CADR PAIRS)))
        (T (CONS (QUOTE PROGN)
                 (CONS ($SETF-EXPAND-1 (CAR PAIRS) ($CADR PAIRS))
                       (LIST ($SETF-EXPAND ($CDDR PAIRS))))))))
(DEFMACRO SETF (&REST PAIRS) ($SETF-EXPAND PAIRS))
(DEFMACRO PUSH (ITEM PLACE)
  ($SETF-EXPAND-1 PLACE (LIST (QUOTE CONS) ITEM PLACE)))
(DEFMACRO INCF (PLACE &REST DELTA)
  ($SETF-EXPAND-1 PLACE (LIST (QUOTE +) PLACE (IF DELTA (CAR DELTA) 1))))

; FLET — the reference's definition: LET over LAMBDAs, so clauses are
; parallel and do not see one another. Each clause is
; (name (params...) body...).
(DEFMACRO FLET (BINDINGS &REST BODY)
  (CONS (QUOTE LET)
        (CONS (MAPCAR (LAMBDA (B) ($FLET-BINDING B)) BINDINGS)
              BODY)))
(DEFUN $FLET-BINDING (CLAUSE)
  (LIST (CAR CLAUSE) (CONS (QUOTE LAMBDA) (CDR CLAUSE))))

; LABELS — like FLET, but every clause sees every clause (and itself),
; so local functions may recurse and call one another (the reference
; does not define LABELS). Closures here capture variables by value, so
; LET-then-SETQ cannot tie the knot: a closure made before the SETQ
; would still see the old NIL. Instead the closures live in one
; mutable array (the box) and each one rebinds its siblings from the
; box when called; the body does the same once the box is filled. A
; sibling a clause's own parameter shadows is left out of its rebinding.
(DEFUN $LABELS-PARAM-NAMES (PARAMS)
  (LET ((NAMES (QUOTE ())) (P PARAMS))
    (WHILE (CONSP P)
      (PROGN (SETQ NAMES (CONS (IF (CONSP (CAR P)) (CAR (CAR P)) (CAR P)) NAMES))
             (SETQ P (CDR P))))
    NAMES))
(DEFUN $LABELS-REBIND (BOX NAMES SHADOWED)
  (LET ((I 0) (N NAMES) (ACC (QUOTE ())))
    (WHILE N
      (PROGN (IF (MEMBER (CAR N) SHADOWED)
                 (QUOTE ())
                 (SETQ ACC (CONS (LIST (CAR N) (LIST (QUOTE FETCH) BOX I)) ACC)))
             (SETQ I (+ I 1))
             (SETQ N (CDR N))))
    (REVERSE ACC)))
(DEFMACRO LABELS (BINDINGS &REST BODY)
  (LET ((BOX (GENSYM))
        (NAMES (MAPCAR (LAMBDA (B) (CAR B)) BINDINGS))
        (STORES (QUOTE ()))
        (I 0)
        (B BINDINGS))
    (WHILE B
      (PROGN
        (SETQ STORES
              (CONS (LIST (QUOTE STORE) BOX I
                          (LIST (QUOTE LAMBDA) (CAR (CDR (CAR B)))
                                (CONS (QUOTE LET)
                                      (CONS ($LABELS-REBIND BOX NAMES
                                                            ($LABELS-PARAM-NAMES (CAR (CDR (CAR B)))))
                                            (CDR (CDR (CAR B)))))))
                    STORES))
        (SETQ I (+ I 1))
        (SETQ B (CDR B))))
    (CONS (QUOTE LET)
          (CONS (LIST (LIST BOX (LIST (QUOTE ARRAY) I)))
                (APPEND (REVERSE STORES)
                        (LIST (CONS (QUOTE LET)
                                    (CONS ($LABELS-REBIND BOX NAMES (QUOTE ())) BODY))))))))

