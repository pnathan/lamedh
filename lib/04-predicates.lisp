(defun equal (a b)
  "Recursively checks if two S-expressions are equal."
  (if (atom a)
      (eq a b)
      (if (atom b)
          nil
          (if (equal (car a) (car b))
              (equal (cdr a) (cdr b))
              nil))))

;; float32 (#425) is optional for a host: a port without single-precision
;; floats has no FLOAT32P builtin, and no value it could be true of. The
;; stdlib calls FLOAT32P from 05-math, 21-cl-compat, 29-protocols and
;; 35-json, so give such a host the constant-false predicate.
(if (boundp 'float32p) nil (defun float32p (x) nil))
