;;; Functional list toolkit (issue #143, epic #141).
;;;
;;; CONVENTION: function-first argument order, matching Common Lisp and the
;;; map* family (mapcar/maplist/mapc/mapcon) — the function or predicate comes
;;; first, the collection last. This nests cleanly: (filter #'evenp (mapcar ...)).
;;; The item-search helpers FIND and POSITION take (item list), like MEMBER.
;;; Functions that take only a count/index (take, drop, iota, ...) keep their
;;; collection/natural order.
;;;
;;; All functions are non-mutating.

;;; ---- folding / reduction -------------------------------------------------

(defun foldl-aux (fn acc lst)
  (if (null lst)
      acc
      (foldl-aux fn (funcall fn acc (car lst)) (cdr lst))))

(defun reduce (fn lst &rest init)
  "Reduce LST left-to-right with binary FN.
With no INIT: seeds from the first element; an empty LST calls (FN) with no args.
With INIT supplied: folds starting from INIT (so an empty LST returns INIT)."
  (if init
      (foldl-aux fn (car init) lst)
      (cond ((null lst) (funcall fn))
            ((null (cdr lst)) (car lst))
            (t (foldl-aux fn (car lst) (cdr lst))))))

(defun foldr (fn lst init)
  "Right fold: (FN e0 (FN e1 (... (FN eN INIT))))."
  (if (null lst)
      init
      (funcall fn (car lst) (foldr fn (cdr lst) init))))

;;; ---- filtering -----------------------------------------------------------

(defun $filter-aux (pred lst acc)
  (cond ((null lst) (reverse-aux acc nil))
        ((funcall pred (car lst)) ($filter-aux pred (cdr lst) (cons (car lst) acc)))
        (t ($filter-aux pred (cdr lst) acc))))

(defun map (f xs)
  "The list of (f x) for each x of the list XS.  `(require 'protocols)' makes
MAP generic over arrays and strings too, with this as its fallback."
  (mapcar f xs))

(defun for-each (f xs)
  "Call F on each element of the list XS, for effect.  `(require 'protocols)'
makes FOR-EACH generic over arrays, strings and hash tables too."
  (mapc f xs))

(defun filter (pred lst)
  "Return the elements of LST for which PRED is non-NIL."
  ($filter-aux pred lst nil))

(defun remove-if-not (pred lst)
  "Alias for FILTER: keep elements satisfying PRED."
  (filter pred lst))

(defun remove-if (pred lst)
  "Return the elements of LST for which PRED is NIL."
  (filter (lambda (x) (not (funcall pred x))) lst))

;;; ---- searching -----------------------------------------------------------

(defun find-if (pred lst)
  "Return the first element of LST satisfying PRED, or NIL."
  (cond ((null lst) nil)
        ((funcall pred (car lst)) (car lst))
        (t (find-if pred (cdr lst)))))

(defun find (item lst)
  "Return ITEM if it is EQUAL to some element of LST, else NIL."
  (find-if (lambda (x) (equal x item)) lst))

(defun position-if-aux (pred lst i)
  (cond ((null lst) nil)
        ((funcall pred (car lst)) i)
        (t (position-if-aux pred (cdr lst) (+ i 1)))))

(defun position-if (pred lst)
  "Return the 0-based index of the first element satisfying PRED, or NIL."
  (position-if-aux pred lst 0))

(defun position (item lst)
  "Return the 0-based index of the first element EQUAL to ITEM, or NIL."
  (position-if (lambda (x) (equal x item)) lst))

(defun count-if (pred lst)
  "Count the elements of LST satisfying PRED."
  (cond ((null lst) 0)
        ((funcall pred (car lst)) (+ 1 (count-if pred (cdr lst))))
        (t (count-if pred (cdr lst)))))

;;; ---- quantifiers ---------------------------------------------------------

(defun every (pred lst)
  "Non-NIL iff PRED holds for every element of LST."
  (cond ((null lst) t)
        ((funcall pred (car lst)) (every pred (cdr lst)))
        (t nil)))

(defun exists (pred lst)
  "Return the first non-NIL (PRED element), or NIL."
  (if (null lst)
      nil
      (let ((r (funcall pred (car lst))))
        (if r r (exists pred (cdr lst))))))

(defun notany (pred lst)
  "Non-NIL iff PRED holds for no element of LST."
  (not (exists pred lst)))

(defun notevery (pred lst)
  "Non-NIL iff PRED fails for at least one element of LST."
  (not (every pred lst)))

;;; ---- mapping that concatenates -------------------------------------------

(defun $mapcan-append-aux (rs acc)
  (if (null rs)
      acc
      ($mapcan-append-aux (cdr rs) (append (car rs) acc))))

(defun $mapcan-aux (fn lst rs)
  (if (null lst)
      ($mapcan-append-aux rs nil)
      ($mapcan-aux fn (cdr lst) (cons (funcall fn (car lst)) rs))))

(defun mapcan (fn lst)
  "Map FN over LST and APPEND the resulting lists."
  ;; Collect the results in reverse, then append right to left: the same
  ;; FN call order and the same APPENDs as the nested form, in constant stack.
  ($mapcan-aux fn lst nil))

;;; ---- slicing -------------------------------------------------------------

(defun $take-aux (lst n acc)
  (if (or (null lst) (< n 1))
      (reverse-aux acc nil)
      ($take-aux (cdr lst) (- n 1) (cons (car lst) acc))))

(defun take (lst n)
  "Return the first N elements of LST (fewer if LST is shorter)."
  ($take-aux lst n nil))

(defun drop (lst n)
  "Return LST with its first N elements removed."
  (if (or (null lst) (< n 1))
      lst
      (drop (cdr lst) (- n 1))))

(defun $take-while-aux (pred lst acc)
  (cond ((null lst) (reverse-aux acc nil))
        ((funcall pred (car lst)) ($take-while-aux pred (cdr lst) (cons (car lst) acc)))
        (t (reverse-aux acc nil))))

(defun take-while (pred lst)
  "Return the leading elements of LST that satisfy PRED."
  ($take-while-aux pred lst nil))

(defun drop-while (pred lst)
  "Return LST after dropping its leading elements that satisfy PRED."
  (cond ((null lst) nil)
        ((funcall pred (car lst)) (drop-while pred (cdr lst)))
        (t lst)))

(defun $butlast-aux (lst acc)
  (if (or (null lst) (null (cdr lst)))
      (reverse-aux acc nil)
      ($butlast-aux (cdr lst) (cons (car lst) acc))))

(defun butlast (lst)
  "Return LST without its last element."
  ($butlast-aux lst nil))

;;; ---- combining / generating ----------------------------------------------

(defun $zip-aux (a b acc)
  (if (or (null a) (null b))
      (reverse-aux acc nil)
      ($zip-aux (cdr a) (cdr b) (cons (list (car a) (car b)) acc))))

(defun zip (a b)
  "Pair up elements of A and B into a list of two-element lists; stops at the
shorter input."
  ($zip-aux a b nil))

(defun unzip (pairs)
  "Inverse of ZIP: given a list of two-element lists, return a two-element list
holding the list of firsts and the list of seconds. (unzip (zip a b)) recovers
(list a b) up to the shorter length."
  (list (mapcar (lambda (p) (car p)) pairs)
        (mapcar (lambda (p) (car (cdr p))) pairs)))

(defun iota-aux (n start step acc)
  (if (< n 1)
      (reverse acc)
      (iota-aux (- n 1) (+ start step) step (cons start acc))))

(defun iota (n &rest opts)
  "Return a list of N integers. (iota N) -> 0..N-1; (iota N START) and
(iota N START STEP) shift and scale."
  (let ((start (if opts (car opts) 0))
        (step (if (and opts (cdr opts)) (car (cdr opts)) 1)))
    (iota-aux n start step nil)))

(defun range (start end &rest opts)
  "Return START, START+STEP, ... up to but excluding END (STEP defaults to 1)."
  (let ((step (if opts (car opts) 1)))
    (range-aux start end step nil)))

(defun range-aux (cur end step acc)
  (if (if (> step 0) (< cur end) (> cur end))
      (range-aux (+ cur step) end step (cons cur acc))
      (reverse acc)))

(defun list-tabulate (fn n)
  "Return the list ((fn 0) (fn 1) ... (fn N-1))."
  (mapcar fn (iota n)))

(defun enumerate (lst &optional start)
  "Pair each element with its index: ((0 a) (1 b) ...). START (default 0)
offsets the indices. Same two-element-list shape as ZIP."
  (let ((from (if start start 0)))
    (zip (iota (length lst) from) lst)))

;;; ---- partitioning / grouping ---------------------------------------------

(defun partition (pred lst)
  "Return (MATCHES NON-MATCHES) splitting LST by PRED, order preserved."
  (list (filter pred lst)
        (remove-if pred lst)))

(defun group-by-aux (fn lst acc)
  (if (null lst)
      acc
      (let* ((x (car lst))
             (k (funcall fn x))
             (cell (assoc k acc)))
        (group-by-aux
         fn (cdr lst)
         (if cell
             (group-by-update acc k (append (cdr cell) (list x)))
             (append acc (list (cons k (list x)))))))))

(defun group-by-update (alist key newval)
  (mapcar (lambda (cell)
            (if (equal (car cell) key)
                (cons key newval)
                cell))
          alist))

(defun group-by (fn lst)
  "Group elements of LST by (FN element); return an alist of (key . elements)
with keys in first-seen order."
  (group-by-aux fn lst nil))

(defun frequencies (lst)
  "Count occurrences: an alist of (element . count), keys in first-seen
order (EQUAL comparison, like GROUP-BY)."
  (mapcar (lambda (cell) (cons (car cell) (length (cdr cell))))
          (group-by #'identity lst)))

(defun sort-by (lst keyfn &optional pred)
  "Sort LST ascending by (KEYFN element); collection first, like SORT.
PRED (default #'<) compares the extracted keys."
  (let ((cmp (if pred pred #'<)))
    (sort lst (lambda (a b) (funcall cmp (funcall keyfn a) (funcall keyfn b))))))

;;; ---- de-duplication / flattening -----------------------------------------

(defun $hash-key-safe-p (x)
  "True if X is built only from numbers, strings and symbols (conses of them
included): values whose EQUAL is exactly EQUAL-keyed hash-table lookup on
every host. Structs are not: the SBCL port's EQUAL-test tables compare them
by identity, where EQUAL here compares their fields."
  (cond ((null x) t)
        ((atom x) (or (numberp x) (stringp x) (symbolp x)))
        (t (and ($hash-key-safe-p (car x)) ($hash-key-safe-p (cdr x))))))

(defun $remove-duplicates-aux (lst seen others acc)
  "SEEN is a hash set of the hash-key-safe elements kept so far; OTHERS a
list of the rest. An element and its EQUAL duplicates are all safe or all
not, so each is checked against only the one store it could be in."
  (cond ((null lst) (reverse-aux acc nil))
        (($hash-key-safe-p (car lst))
         (if (gethash seen (car lst))
             ($remove-duplicates-aux (cdr lst) seen others acc)
             (progn
               (sethash seen (car lst) t)
               ($remove-duplicates-aux (cdr lst) seen others (cons (car lst) acc)))))
        ((member (car lst) others)
         ($remove-duplicates-aux (cdr lst) seen others acc))
        (t ($remove-duplicates-aux (cdr lst) seen (cons (car lst) others)
                                   (cons (car lst) acc)))))

(defun remove-duplicates (lst)
  "Return LST with later EQUAL duplicates removed (keeps first occurrence).
Linear for numbers, strings, symbols and lists of them (issue #510); other
elements fall back to a scan of the earlier such elements."
  ($remove-duplicates-aux lst (make-hash-table) nil nil))

(defun remove-all (lst item)
  "Return LST with every element EQUAL to ITEM removed."
  (filter (lambda (x) (not (equal x item))) lst))

(defun proper-list-p (x)
  "T when X is a proper (nil-terminated) list."
  (cond ((null x) t)
        ((consp x) (proper-list-p (cdr x)))
        (t ())))

(defun flatten (tree)
  "Flatten nested PROPER lists into one flat list of leaves. A dotted
pair is a LEAF, not structure -- (flatten '((1 . 2) (3 4))) is
((1 . 2) 3 4). (Pre-0.3 flatten recursed into pairs and silently
destroyed alist/coordinate-shaped data.) A dotted tail on TREE itself
is also kept as a leaf."
  (cond ((null tree) ())
        ((not (consp tree)) (list tree))
        (t (let ((head (car tree)))
             (append (if (and (consp head) (proper-list-p head))
                         (flatten head)
                         (list head))
                     (flatten (cdr tree)))))))

;;; ---- combinators ---------------------------------------------------------

(defun identity (x)
  "Return X unchanged."
  x)

(defun complement (fn)
  "Return a predicate that negates FN."
  (lambda (&rest args) (not (apply fn args))))

(defun constantly (x)
  "Return a function that ignores its arguments and always returns X."
  (lambda (&rest args) x))

(defun compose (f g)
  "Return a function computing (F (G args...))."
  (lambda (&rest args) (funcall f (apply g args))))

(defun curry (fn &rest pre)
  "Return a function that prepends PRE to its arguments before calling FN."
  (lambda (&rest rest) (apply fn (append pre rest))))
