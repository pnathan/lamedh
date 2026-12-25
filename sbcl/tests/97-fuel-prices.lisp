;; What primitives and forms cost under a fuel budget: docs/fuel.md (#809).
;; The rows of the reference implementation's tests/test_fuel_size_prices.rs for
;; what this host has, and the costs that depend on how a host runs a form. The
;; file passes unmodified on the reference implementation with
;; `lamedh --library all --test`.

(def fp-s31 "0123456789012345678901234567890")
(def fp-s33 "012345678901234567890123456789012")
(def fp-l4 '(a b c d))
(def fp-nested '((a . 1) ("bc" . 2) (c d)))
(def fp-al '((a . 1) ("xx" . 2) ("yy" . 3)))
(def fp-arr ($list->array '(1 (2 3) "x")))
(def fp-tab (let ((h (make-hash-table))) (sethash h 'a 1) (sethash h '(1 2) 2) h))
(def fp-bytes (string->utf8* fp-s33))
(def fp-err (make-error fp-s33 '(1 2)))
(def fp-re (regex-compile* "ab"))
(defrecord fp-pt (x any) (y any))
(def fp-p1 (make-fp-pt 1 '(2)))
(def fp-p2 (make-fp-pt 1 '(2)))
(def fp-p3 (make-fp-pt 2 '(2)))
(defrecord fp-pair (a int64) (b int64))
(def fp-q (make-fp-pair 1 2))
(defrecord fp-vec (xs (array int64)))
(def fp-v (make-fp-vec ($list->array '(1 2 3))))
(def fp-long-name (intern fp-s33))
(def fp-f1 (lambda (x) (car x)))
(def fp-f2 (lambda (x) (car x)))
(def fp-made (make-environment (make-environment (the-environment))))
(defmacro fp-twice (x) (list 'progn x x))

(defun fp-size (form)
  "T(FORM): its entry price, for a form whose symbols have short names."
  (cond ((consp form) (+ 1 (fp-size (car form)) (fp-size (cdr form))))
        ((stringp form) (quotient (+ 31 (string-length* form)) 32))
        (t 0)))

(def fp-raw
  (lambda (form)
    (with-fuel 1000000
      (let ((before (kernel-fuel-remaining)))
        (eval form)
        (- before (kernel-fuel-remaining))))))

(defun fp-units (form)
  "The units for evaluating FORM, less its entry price."
  (- (+ 1 (fp-raw form)) (fp-raw nil) (fp-size form)))

(defun fp-added (form)
  "The units for a call beyond its steps. Its operands are single steps."
  (- (fp-units form) 1 (length form)))

(defun fp-wrong (measure rows)
  "The rows (FORM UNITS) that MEASURE disagrees with, with what it says."
  (cond ((null rows) nil)
        ((eql (funcall measure (car (car rows))) (cadr (car rows)))
         (fp-wrong measure (cdr rows)))
        (t (cons (list (car rows) (funcall measure (car (car rows))))
                 (fp-wrong measure (cdr rows))))))

(deftest fuel-price-lists-and-arrays
  (assert-equal
   (fp-wrong #'fp-added
   '(
     ((cons 1 fp-l4) 0)
     (($length fp-l4) 4)
     ((last fp-l4) 4)
     ((nth 2 fp-l4) 2)
     ((nth 9 fp-l4) 4)
     ((nthcdr 2 fp-l4) 2)
     ((append fp-l4 fp-l4 '(1)) 8)
     ((append fp-l4) 0)
     ((assoc 'a fp-al) 1)
     ((assoc "yy" fp-al) 5)
     ((assoc "y" fp-al) 3)
     ((subst 'x 'q fp-l4) 13)
     ((subst 'x fp-l4 fp-l4) 1)
     ((sublis fp-al fp-l4) 26)
     ((princ-to-string fp-long-name) 4)
     ((boundp fp-long-name) 1)
     ((gethash fp-tab 'a) 0)
     ((gethash fp-tab '(1 2)) 4)
     ((gethash fp-tab '(1 3)) 2)
     ((keys fp-tab) 2)
     ((array 100) 100)
     ((typed-array 100 'float64) 25)
     (($list->array fp-l4) 4)
     (($array->list fp-arr) 3)
     ((record-new 'fp-pt 1 2) 2)
     ((record-with fp-p1 'x 2) 2)
     ((record-fields fp-p1) 2)
     ((record-ref fp-p1 'x) 0)
     ((putp 'sym 'key 1) 1)
     ((plist 'no-such-plist) 0)))
   nil))

(deftest fuel-price-comparing
  (assert-equal
   (fp-wrong #'fp-added
   '(
     ((eq 1 1) 0)
     ((eq fp-l4 fp-l4) 0)
     ((eq fp-s33 fp-s33) 2)
     ((eq fp-s33 fp-s31) 0)
     ((eq fp-p1 fp-p1) 0)
     ((eq fp-p1 fp-p2) 4)
     ((eq fp-p1 fp-p3) 2)
     ((eq fp-f1 fp-f1) 2)
     ((eq fp-f1 fp-f2) 4)
     ((eq fp-err fp-err) 0)))
   nil))

(deftest fuel-price-text
  (assert-equal
   (fp-wrong #'fp-added
   '(
     ((concat fp-s31 fp-s33) 2)
     ((substring fp-s33 0 1) 2)
     ((index fp-s33 1) 2)
     ((string-length* fp-s33) 2)
     ((number->string 12) 1)
     ((intern fp-s33) 2)
     ((make-error fp-s33) 0)
     ((make-error '(12)) 2)
     ((error-message fp-err) 2)
     ((string->utf8* fp-s33) 33)
     ((utf8->string* fp-bytes) 33)
     ((string-upcase* fp-s33) 4)
     ((string->list* fp-s33) 68)
     ((string-split* "a,b" ",") 5)
     ((string-join* '("ab" "cd") fp-s31) 4)
     ((prin1-to-string fp-nested) 9)
     ((princ-to-string fp-s33) 4)
     ((read-from-string "(a b)") 3)
     ((regex-compile* "a+b") 3)
     ((regex-is-match* fp-re fp-s33) 4)
     ((regex-is-match* "ab" fp-s33) 6)
     ((regex-find-all* fp-re "xabx") 7)
     ((regex-replace-all* fp-re "ab" fp-s33) 6)
     ((regex-replace-all* "b" "abbb" "") 3)
     ((regex-replace-all* "b" "abbb" "x") 6)))
   nil))

(deftest fuel-price-calls-and-the-system
  (assert-equal
   (fp-wrong #'fp-added
   '(
     ((apply list fp-l4) 4)
     ((mapcar car '((1) (2))) 2)
     ((sort '(1) <) 1)
     ((sort '(1 3 2 4) <) 9)
     ((optimize '(f x y)) 6)
     ((file-exists-p "/no/such/file") 101)
     ((make-environment) 100000)))
   nil))

(deftest fuel-price-forms
  (assert-equal
   (fp-wrong #'fp-units
   '(
     (((lambda (a &rest r) a) 1 2 3) 8)
     (`(a b) 3)
     (`(a ,fp-l4 ,@fp-l4) 9)
     ((catch "ab" (throw "ab" 1)) 6)
     ((catch "ab" (catch "cd" (throw "ab" 1))) 9)
     ;; The definition forms cost 2 at each evaluation.
     ((defun fp-new (x) x) 2)
     ((defmacro fp-new-macro (x) x) 2)
     ((defexpr fp-new-fexpr (x) x) 2)
     ;; Eight names that nothing is evaluated for cost 1.
     ((lambda (a b c d e f g) 1) 1)
     ((lambda (a b c d e f g h) 1) 2)
     ((prog (a b c d e f g h) (return 1)) 4)
     ((label f (lambda (x) x)) 2)
     ;; The body of a constructor and of an accessor.
     ((make-fp-pair 1 2) 11)
     ((fp-pair-a fp-q) 7)
     ;; An array taken out costs its size.
     ((fp-vec-xs fp-v) 10)
     ;; The optional names become one `&rest` parameter.
     ((defun fp-new (x &optional a b c d e f g h) x) 2)
     ;; The expander: the form, the operator, the quoted symbol, two variables.
     ;; Then `(progn 1 1)`: three conses and three steps. The call is a step.
     ((fp-twice 1) 12)
     ;; A value in a quoted `define` becomes code.
     ((define '((fp-d1 (quote (a b c))))) 8)
     ;; Two environments that `make-environment` made are passed.
     ((eval 'fp-s33 fp-made) 7)
     ;; Halves: `(1 3)`, `(2 4)`, then a merge, each comparison at 1 and the
     ;; body of the closure at 4.
     ((sort '(1 3 2 4) (lambda (a b) (< a b))) 33)))
   nil))

(def fp-log nil)
(deftest fuel-sort-order
  ;; The left half first; a comparison is of the right head with the left one.
  (assert-equal
   (progn (setq fp-log nil)
          (sort '(1 2 3 4 5) (lambda (a b) (setq fp-log (cons (list a b) fp-log)) (< a b)))
          fp-log)
   '((3 2) (3 1) (4 3) (5 4) (2 1))))

(deftest fuel-sort-is-stable
  (assert-equal (sort '((1 a) (0 b) (1 c) (0 d)) (lambda (a b) (< (car a) (car b))))
                '((0 b) (0 d) (1 a) (1 c))))

(deftest fuel-small-budgets-stop-large-work
  ;; As a tree, 2^40 conses.
  (assert-equal
   (let ((deep 1) (other 1))
     (dotimes (i 40) (setq deep (cons deep deep)) (setq other (cons other other)))
     (mapcar (lambda (f)
               (handler-case (with-fuel 10000 (funcall f) 'ran) (error (e) 'stopped)))
             (list (lambda () (princ-to-string deep))
                   (lambda () (subst 1 2 deep))
                   (lambda () (assoc deep (list (cons other 1))))
                   (lambda () (gethash fp-tab deep))
                   (lambda () (eval deep))
                   (lambda () (array 100000))
                   (lambda () (catch deep (throw other 1))))))
   '(stopped stopped stopped stopped stopped stopped stopped)))

(deftest fuel-shared-parts-are-not-walked
  ;; The same object of 2^60 conses costs nothing to compare, and takes no time.
  (assert-equal
   (let ((deep 1))
     (dotimes (i 60) (setq deep (cons deep deep)))
     (with-fuel 1000
       (list (cdr (assoc deep (list (cons deep 'found))))
             (subst 'new deep (list deep))
             (handler-case (car (string-length* deep)) (error (e) 'refused)))))
   '(found (new) refused)))

(deftest fuel-definition-price-needs-the-library
  ;; A `defun` whose helper the program replaced costs what the helper does.
  (assert-true
   (> (let (($defun-auto-compile (lambda (name) (let ((n 0)) (while (< n 50) (setq n (+ n 1))) name))))
        (with-fuel 1000000
          (let ((before (kernel-fuel-remaining)))
            (eval '(defun fp-late (x) x) (the-environment))
            (- before (kernel-fuel-remaining)))))
      300)))

(deftest catch-compares-tags-by-value
  (assert-equal (catch "ab" (catch "cd" (throw "ab" 1) 2) 3) 1))
