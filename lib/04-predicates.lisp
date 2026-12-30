(defun equal (a b)
  "Recursively checks if two S-expressions are equal."
  (if (atom a)
      ($atom-equal a b)
      (if (atom b)
          nil
          (if (equal (car a) (car b))
              (equal (cdr a) (cdr b))
              nil))))
;; $ATOM-EQUAL is the atom case of EQUAL (#816): the Rust host provides it as
;; a builtin that never calls EQ, so EQUAL keeps its meaning when EQ becomes
;; pointer identity. Ports without the builtin still compare atoms by
;; content in EQ, so they fall back to EQ here.
(if (boundp '$atom-equal) nil (def $atom-equal eq))
;; Hygienic aliases for macro expansions. Lamedh is a Lisp-1, so an
;; expansion that calls CONSP, NULL or EQUAL by name is hijacked by any local
;; binding of that name at the call site (a parameter named NULL, a LET of
;; EQUAL). Stdlib macros (MATCH, VARIANT-CASE, ...) call these private names
;; instead; each holds the same closure, and they share its native twin
;; (src/evaluator/intrinsics.rs), so the call costs what CONSP's would.
(def $hyg-consp consp)
(def $hyg-null null)
(def $hyg-equal equal)

;; float32 (#425) is optional for a host: a port without single-precision
;; floats has no FLOAT32P builtin, and no value it could be true of. The
;; stdlib calls FLOAT32P from 05-math, 21-cl-compat, 29-protocols and
;; 35-json, so give such a host the constant-false predicate.
(if (boundp 'float32p) nil (defun float32p (x) nil))

;; Integers of a declared width (#821) are optional for a host in the same
;; way: without them every integer is an S64.
(if (boundp 'integer-type)
    nil
    (defun integer-type (x)
      (if (and (numberp x) (not (floatp x))) 's64 nil)))

(defun $sized-p (x)
  "T when X is an integer of a declared width (S8 ... U64) other than S64."
  (let ((ty (integer-type x)))
    (if ty (not (eq ty 's64)) nil)))

(defun $refuse-sized (x name)
  "X, or an error when X is a sized integer (#821). For the bounds and counts
of the function NAME, whose arithmetic would wrap at the width of X."
  (if ($sized-p x)
      (error (concat name ": expected a plain integer, got " (prin1-to-string x)))
      x))
