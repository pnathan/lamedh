;;; Consing and tree-structure benchmark suite, Lamedh edition.
;;; See ../README.md. Every workload returns an integer checksum that must
;;; match the SBCL, Chez and Rust editions; the driver (../run.sh) checks it.
;;;
;;;   lamedh consing.lisp            run every workload
;;;   lamedh consing.lisp NAME...    run only the named workloads
;;;   CONSING_ONESHOT=1 lamedh consing.lisp NAME
;;;                                  one untimed call (for cachegrind / DHAT)
;;;
;;; Output, one line per timed block:
;;;   RESULT <workload> <block> <ops> <elapsed-ns> <checksum>
;;; Plain DEFUN throughout: this measures what a user gets by default.

;; The default boot no longer loads the LHT library (0.5.0); builds without
;; REQUIRE have it built in or (0.4.0) lack it.
(if (boundp 'require) (errorset '(require 'hashtable)) nil)

;;; ---- harness ---------------------------------------------------------------

(def *target-ns* 100000000)   ; a timed block runs the thunk until >= 100 ms
(def *blocks* 3)

(defun emit (name blk ops ns chk)
  (princ "RESULT ") (princ name) (princ " ") (princ blk) (princ " ")
  (princ ops) (princ " ") (princ ns) (princ " ") (princ chk) (terpri))

(defun bench (name ops thunk)
  (let ((chk (funcall thunk)) (blk 0))
    (while (< blk *blocks*)
      (let ((t0 (os-monotonic-nanos*)) (iters 0) (el 0))
        (while (< el *target-ns*)
          (setq chk (funcall thunk))
          (setq iters (+ iters 1))
          (setq el (- (os-monotonic-nanos*) t0)))
        (emit name blk (* ops iters) el chk))
      (setq blk (+ blk 1)))))

;;; ---- shared helpers ----------------------------------------------------------

(defun lcg (x) (mod (+ (* x 1664525) 1013904223) 4294967296))
(defun rand-list (n x acc)
  (if (= n 0) acc (rand-list (- n 1) (lcg x) (cons x acc))))
(defun iota-down (n acc) (if (= n 0) acc (iota-down (- n 1) (cons n acc))))
(defun rev (l acc) (if (null l) acc (rev (cdr l) (cons (car l) acc))))
(defun lhash (l acc)
  (if (null l) acc (lhash (cdr l) (mod (+ (* acc 31) (car l)) 1000000007))))
(defun tsize (e) (if (consp e) (+ 1 (tsize (car e)) (tsize (cdr e))) 1))

(def *n* 200000)
(def *xs* (iota-down *n* nil))          ; 1..n
(def *ys* (iota-down *n* nil))          ; equal to *xs*, distinct cells
(def *short* (iota-down 10 nil))
(def *rs* (rand-list 50000 42 nil))     ; 50k LCG integers

;;; ---- lists --------------------------------------------------------------------

(defun build (n acc) (if (= n 0) acc (build (- n 1) (cons n acc))))
(defun w-cons-build () (car (build *n* nil)))
(defun w-length () (length *xs*))
(defun w-reverse () (car (reverse *xs*)))
(defun w-reverse-lisp () (car (rev *xs* nil)))
(defun w-append () (length (append *xs* *short*)))
(defun w-mapcar () (car (mapcar (lambda (x) (+ x 1)) *xs*)))
(defun w-filter () (car (filter (lambda (x) (= (mod x 2) 0)) *xs*)))
(defun w-fold () (reduce (lambda (a b) (+ a b)) *xs* 0))
(def *xs1k* (iota-down 1000 nil))
(defun nth-loop (i acc) (if (= i 1000) acc (nth-loop (+ i 1) (+ acc (nth i *xs1k*)))))
(defun w-nth () (nth-loop 0 0))
(defun w-sort () (lhash (sort *rs* (function <)) 0))
(defun split (l a b) (if (null l) (cons a b) (split (cdr l) (cons (car l) b) a)))
(defun merge2 (a b acc)
  (cond ((null a) (rev acc b))
        ((null b) (rev acc a))
        ((< (car b) (car a)) (merge2 a (cdr b) (cons (car b) acc)))
        (t (merge2 (cdr a) b (cons (car a) acc)))))
(defun msort (l)
  (if (or (null l) (null (cdr l))) l
      (let ((h (split l nil nil)))
        (merge2 (msort (car h)) (msort (cdr h)) nil))))
(defun w-msort () (lhash (msort *rs*) 0))
(defun w-equal () (if (equal *xs* *ys*) 1 0))

;;; ---- trees ---------------------------------------------------------------------

;; Binary-trees (Computer Language Benchmarks Game shape), max depth 12.
(defun bt-make (d) (if (= d 0) (cons nil nil) (cons (bt-make (- d 1)) (bt-make (- d 1)))))
(defun bt-check (tr) (if (null (car tr)) 1 (+ 1 (bt-check (car tr)) (bt-check (cdr tr)))))
(defun bt-iter (i d acc) (if (= i 0) acc (bt-iter (- i 1) d (+ acc (bt-check (bt-make d))))))
(defun pow2 (k) (if (= k 0) 1 (* 2 (pow2 (- k 1)))))
(defun bt-depths (d maxd acc)
  (if (> d maxd) acc
      (bt-depths (+ d 2) maxd (+ acc (bt-iter (pow2 (+ (- maxd d) 4)) d 0)))))
(defun binary-trees (maxd)
  (let ((stretch (bt-check (bt-make (+ maxd 1))))
        (long (bt-make maxd)))
    (+ stretch (bt-depths 4 maxd 0) (bt-check long))))
(def *bt-ops* (binary-trees 12))       ; nodes allocated = nodes checked
(defun w-binary-trees () (binary-trees 12))

;; Persistent BST: node = (key . (left . right)).
(defun bst-insert (tr k)
  (cond ((null tr) (cons k (cons nil nil)))
        ((< k (car tr)) (cons (car tr) (cons (bst-insert (cadr tr) k) (cddr tr))))
        ((< (car tr) k) (cons (car tr) (cons (cadr tr) (bst-insert (cddr tr) k))))
        (t tr)))
(defun bst-from (l tr) (if (null l) tr (bst-from (cdr l) (bst-insert tr (car l)))))
(defun bst-find (tr k)
  (cond ((null tr) 0)
        ((< k (car tr)) (bst-find (cadr tr) k))
        ((< (car tr) k) (bst-find (cddr tr) k))
        (t 1)))
(defun bst-find-all (tr l acc) (if (null l) acc (bst-find-all tr (cdr l) (+ acc (bst-find tr (car l))))))
(defun bst-sum (tr) (if (null tr) 0 (+ (car tr) (bst-sum (cadr tr)) (bst-sum (cddr tr)))))
(def *tkeys* (rand-list 20000 7 nil))
(def *bst* (bst-from *tkeys* nil))
(defun w-bst-insert () (bst-sum (bst-from *tkeys* nil)))
(defun w-bst-lookup () (bst-find-all *bst* *tkeys* 0))
(defun w-bst-fold () (bst-sum *bst*))

;; Okasaki red-black tree: node = (color left key right).
(defun red-p (n) (and n (eq (car n) 'r)))
(defun mk (c l k r) (list c l k r))
(defun balance (c l k r)
  (cond ((and (eq c 'b) (red-p l) (red-p (cadr l)))
         (let ((ll (cadr l)))
           (mk 'r (mk 'b (cadr ll) (caddr ll) (cadddr ll)) (caddr l) (mk 'b (cadddr l) k r))))
        ((and (eq c 'b) (red-p l) (red-p (cadddr l)))
         (let ((lr (cadddr l)))
           (mk 'r (mk 'b (cadr l) (caddr l) (cadr lr)) (caddr lr) (mk 'b (cadddr lr) k r))))
        ((and (eq c 'b) (red-p r) (red-p (cadr r)))
         (let ((rl (cadr r)))
           (mk 'r (mk 'b l k (cadr rl)) (caddr rl) (mk 'b (cadddr rl) (caddr r) (cadddr r)))))
        ((and (eq c 'b) (red-p r) (red-p (cadddr r)))
         (let ((rr (cadddr r)))
           (mk 'r (mk 'b l k (cadr r)) (caddr r) (mk 'b (cadr rr) (caddr rr) (cadddr rr)))))
        (t (mk c l k r))))
(defun rb-ins (n k)
  (cond ((null n) (mk 'r nil k nil))
        ((< k (caddr n)) (balance (car n) (rb-ins (cadr n) k) (caddr n) (cadddr n)))
        ((< (caddr n) k) (balance (car n) (cadr n) (caddr n) (rb-ins (cadddr n) k)))
        (t n)))
(defun rb-insert (n k) (let ((s (rb-ins n k))) (mk 'b (cadr s) (caddr s) (cadddr s))))
(defun rb-from (l tr) (if (null l) tr (rb-from (cdr l) (rb-insert tr (car l)))))
(defun rb-find (n k)
  (cond ((null n) 0)
        ((< k (caddr n)) (rb-find (cadr n) k))
        ((< (caddr n) k) (rb-find (cadddr n) k))
        (t 1)))
(defun rb-find-all (tr l acc) (if (null l) acc (rb-find-all tr (cdr l) (+ acc (rb-find tr (car l))))))
(defun rb-sum (n) (if (null n) 0 (+ (caddr n) (rb-sum (cadr n)) (rb-sum (cadddr n)))))
(defun rb-depth (n) (if (null n) 0 (+ 1 (max (rb-depth (cadr n)) (rb-depth (cadddr n))))))
(def *rb* (rb-from *tkeys* nil))
(defun w-rb-insert () (let ((tr (rb-from *tkeys* nil))) (+ (rb-sum tr) (* 1000000000000000 (rb-depth tr)))))
(defun w-rb-lookup () (rb-find-all *rb* *tkeys* 0))

;;; ---- symbolic ------------------------------------------------------------------

;; Gabriel's DERIV.
(defun deriv-aux (a) (list '/ (deriv a) a))
(defun deriv (a)
  (cond ((atom a) (if (eq a 'x) 1 0))
        ((eq (car a) '+) (cons '+ (mapcar (function deriv) (cdr a))))
        ((eq (car a) '-) (cons '- (mapcar (function deriv) (cdr a))))
        ((eq (car a) '*) (list '* a (cons '+ (mapcar (function deriv-aux) (cdr a)))))
        ((eq (car a) '/)
         (list '- (list '/ (deriv (cadr a)) (caddr a))
               (list '/ (cadr a) (list '* (caddr a) (caddr a) (deriv (caddr a))))))
        (t 'error)))
(def *dexpr* '(+ (* 3 x x) (* a x x) (* b x) 5))
(defun deriv-loop (i acc) (if (= i 0) acc (deriv-loop (- i 1) (+ acc (tsize (deriv *dexpr*))))))
(defun w-deriv () (deriv-loop 100 0))

;; Algebraic simplifier: constant folding and identities over n-ary + and *.
(defun numsum (l acc) (cond ((null l) acc) ((numberp (car l)) (numsum (cdr l) (+ acc (car l)))) (t (numsum (cdr l) acc))))
(defun numprod (l acc) (cond ((null l) acc) ((numberp (car l)) (numprod (cdr l) (* acc (car l)))) (t (numprod (cdr l) acc))))
(defun non-nums (l acc) (cond ((null l) (rev acc nil)) ((numberp (car l)) (non-nums (cdr l) acc)) (t (non-nums (cdr l) (cons (car l) acc)))))
(defun nary (op args)
  (cond ((null args) (if (eq op '+) 0 1))
        ((null (cdr args)) (car args))
        (t (cons op args))))
(defun simp-plus (args)
  (let ((s (numsum args 0)) (o (non-nums args nil)))
    (nary '+ (if (= s 0) o (append o (list s))))))
(defun simp-times (args)
  (let ((p (numprod args 1)) (o (non-nums args nil)))
    (cond ((= p 0) 0)
          ((= p 1) (nary '* o))
          (t (nary '* (cons p o))))))
(defun simp-op (op args)
  (cond ((eq op '+) (simp-plus args))
        ((eq op '*) (simp-times args))
        ((eq op '-)
         (cond ((null (cdr args)) (if (numberp (car args)) (- 0 (car args)) (list '- (car args))))
               ((and (numberp (car args)) (numberp (cadr args))) (- (car args) (cadr args)))
               ((equal (cadr args) 0) (car args))
               ((equal (car args) (cadr args)) 0)
               (t (cons '- args))))
        ((eq op '/)
         (cond ((equal (car args) 0) 0)
               ((equal (cadr args) 1) (car args))
               ((equal (car args) (cadr args)) 1)
               (t (cons '/ args))))
        (t (cons op args))))
(defun simp (e) (if (atom e) e (simp-op (car e) (mapcar (function simp) (cdr e)))))
(def *sexpr* (deriv '(+ (* 3 x x x) (* a x x) (* b x) (/ (* x x) (+ x 1)) (- (* x y) 7) 5)))
(defun simp-loop (i acc) (if (= i 0) acc (simp-loop (- i 1) (+ acc (tsize (simp *sexpr*))))))
(defun w-simplify () (simp-loop 100 0))

;;; ---- association lists vs hash tables ----------------------------------------------

(defun mk-keys (i n acc)
  (if (= i n) (rev acc nil)
      (mk-keys (+ i 1) n (cons (intern (concat "K" (number->string i))) acc))))
(defun mk-alist (ks i acc) (if (null ks) (rev acc nil) (mk-alist (cdr ks) (+ i 1) (cons (cons (car ks) i) acc))))
(defun alist-sum (al ks acc) (if (null ks) acc (alist-sum al (cdr ks) (+ acc (cdr (assoc (car ks) al))))))
(def *k16* (mk-keys 0 16 nil))
(def *a16* (mk-alist *k16* 0 nil))
(def *k256* (mk-keys 0 256 nil))
(def *a256* (mk-alist *k256* 0 nil))
(defun w-alist-16 () (alist-sum *a16* *k16* 0))
(defun w-alist-256 () (alist-sum *a256* *k256* 0))

(def *hn* 20000)
(def *hsyms* (mk-keys 0 *hn* nil))
(defun mk-ints (i n acc) (if (= i n) acc (mk-ints (+ i 1) n (cons (mod (* i 2654435761) 4294967296) acc))))
(def *hints* (mk-ints 0 *hn* nil))
(defun h-fill (h ks i) (if (null ks) h (progn (sethash h (car ks) i) (h-fill h (cdr ks) (+ i 1)))))
(defun h-sum (h ks acc) (if (null ks) acc (h-sum h (cdr ks) (+ acc (gethash h (car ks))))))
(def *hsym* (h-fill (make-hash-table) *hsyms* 0))
(def *hint* (h-fill (make-hash-table) *hints* 0))
(defun take-onto (l n acc) (if (= n 0) (rev acc nil) (take-onto (cdr l) (- n 1) (cons (car l) acc))))
(def *hints16* (take-onto *hints* 16 nil))
(defun w-hash-put-sym () (h-sum (h-fill (make-hash-table) *hsyms* 0) *k16* 0))
(defun w-hash-get-sym () (h-sum *hsym* *hsyms* 0))
(defun w-hash-put-int () (h-sum (h-fill (make-hash-table) *hints* 0) *hints16* 0))
(defun w-hash-get-int () (h-sum *hint* *hints* 0))
;; Pure-Lamedh LHT (lib/45-hashtable.lisp, #478); Lamedh only, no checksum peer.
(defun l-fill (h ks i) (if (null ks) h (progn (lht-put! h (car ks) i) (l-fill h (cdr ks) (+ i 1)))))
(defun l-sum (h ks acc) (if (null ks) acc (l-sum h (cdr ks) (+ acc (lht-get h (car ks))))))
(def *lsym* (l-fill (make-lht) *hsyms* 0))
(defun w-lht-put-sym () (l-sum (l-fill (make-lht) *hsyms* 0) *k16* 0))
(defun w-lht-get-sym () (l-sum *lsym* *hsyms* 0))

;;; ---- strings and symbols ----------------------------------------------------------

(defun mk-strs (i n acc) (if (= i n) (rev acc nil) (mk-strs (+ i 1) n (cons (concat "K" (number->string i)) acc))))
(def *hstrs* (mk-strs 0 *hn* nil))
(defun intern-all (l acc) (if (null l) acc (intern-all (cdr l) (if (eq (intern (car l)) (car *hsyms*)) (+ acc 1) acc))))
(defun w-intern () (intern-all *hstrs* 0))
(defun numstr-loop (i n acc) (if (= i n) acc (numstr-loop (+ i 1) n (+ acc (length (concat "K" (number->string i)))))))
(defun w-numstr () (numstr-loop 0 *hn* 0))

;;; ---- drop cost of a long list -------------------------------------------------------

(def *big* nil)
(defun drop-big () (setq *big* nil))   ; SBCL/Chez editions add a full GC here
(def *dropn* 1000000)
(defun w-drop-run (blk)
  (let ((iters 0) (el 0))
    (while (< iters 3)
      (setq *big* (build *dropn* nil))
      (let ((t0 (os-monotonic-nanos*)))
        (drop-big)
        (setq el (+ el (- (os-monotonic-nanos*) t0))))
      (setq iters (+ iters 1)))
    (emit "drop-1m" blk (* iters *dropn*) el *dropn*)))

;;; ---- table and driver -------------------------------------------------------------

(def *workloads*
  (list (list "cons-build" *n* (function w-cons-build))
        (list "length" *n* (function w-length))
        (list "reverse" *n* (function w-reverse))
        (list "reverse-lisp" *n* (function w-reverse-lisp))
        (list "append" *n* (function w-append))
        (list "mapcar" *n* (function w-mapcar))
        (list "filter" *n* (function w-filter))
        (list "fold" *n* (function w-fold))
        (list "nth" 1000 (function w-nth))
        (list "sort" 50000 (function w-sort))
        (list "msort" 50000 (function w-msort))
        (list "equal" *n* (function w-equal))
        (list "binary-trees" *bt-ops* (function w-binary-trees))
        (list "bst-insert" 20000 (function w-bst-insert))
        (list "bst-lookup" 20000 (function w-bst-lookup))
        (list "bst-fold" 20000 (function w-bst-fold))
        (list "rb-insert" 20000 (function w-rb-insert))
        (list "rb-lookup" 20000 (function w-rb-lookup))
        (list "deriv" 100 (function w-deriv))
        (list "simplify" 100 (function w-simplify))
        (list "alist-16" 16 (function w-alist-16))
        (list "alist-256" 256 (function w-alist-256))
        (list "hash-put-sym" *hn* (function w-hash-put-sym))
        (list "hash-get-sym" *hn* (function w-hash-get-sym))
        (list "hash-put-int" *hn* (function w-hash-put-int))
        (list "hash-get-int" *hn* (function w-hash-get-int))
        (list "lht-put-sym" *hn* (function w-lht-put-sym))
        (list "lht-get-sym" *hn* (function w-lht-get-sym))
        (list "intern" *hn* (function w-intern))
        (list "numstr" *hn* (function w-numstr))))

(defun selected-p (name)
  (or (null *argv*) (member name *argv*)))

(def *oneshot* (os-env-get* "CONSING_ONESHOT"))

;; In one-shot mode every workload is preceded by (os-sleep* 0): a no-op whose
;; Rust frame (std::thread::sleep) is the cut point for
;; `valgrind --tool=callgrind --dump-before='*thread*sleep*'`, so dump k+1
;; holds exactly workload k (see ../profile.sh).
(defun run-all (ws)
  (if (null ws) nil
      (let ((w (car ws)))
        (if (selected-p (car w))
            (if *oneshot*
                (progn (os-sleep* 0) (emit (car w) 0 (cadr w) 0 (funcall (caddr w))))
                (bench (car w) (cadr w) (caddr w)))
            nil)
        (run-all (cdr ws)))))

(run-all *workloads*)
(if (selected-p "drop-1m")
    (if *oneshot*
        (progn (os-sleep* 0) (setq *big* (build *dropn* nil))
               (emit "build-1m" 0 *dropn* 0 *dropn*)
               (os-sleep* 0) (drop-big)
               (emit "drop-1m" 0 *dropn* 0 *dropn*))
        (progn (w-drop-run 0) (w-drop-run 1) (w-drop-run 2)))
    nil)
(if *oneshot* (os-sleep* 0) nil)
