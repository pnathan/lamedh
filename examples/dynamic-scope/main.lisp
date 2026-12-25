;;; dynamic-scope -- a dynamic variable against a lexical one.
;;; Shows: a callee sees the caller's binding through `let` or a parameter;
;;; the binding ends when its form exits, by return or by throw; a closure
;;; does not capture it; a declaration does not change closures that exist.
;;; Run: cargo run -- examples/dynamic-scope/main.lisp

(defun make-getter (depth) (lambda () depth))
(def $before (make-getter 10))

(defdynamic *depth* 0 "Current nesting depth")
(defdynamic depth 99)

(defun current () *depth*)
(defun with-parameter (*depth*) (current))
(defun leave-early (*depth*) (throw 'out (current)))

(print (list 'let (let ((*depth* 1)) (current)) (current)))
(print (list 'let* (let* ((*depth* 2) (seen (current))) seen) (current)))
(print (list 'parameter (with-parameter 3) (current)))
(print (list 'throw (catch 'out (leave-early 4)) (current)))
(def $later (let ((*depth* 5)) (lambda () (current))))
(print (list 'closure-called-after (funcall $later)))
(print (list 'declared-after (funcall $before)))
(let ((*depth* 6)) (def $local 7))
(print (list 'def-stays-local (boundp '$local)))
