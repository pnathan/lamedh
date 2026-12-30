;;; The last file of the Skin: what is bound now is a builtin of the reference,
;;; to DESCRIBE.

(def $k-note-builtins (lambda (bs)
  (if ($k-null bs) ()
      (progn
        (if (functionp (car (cdr bs))) (sethash $k-builtins (car (cdr bs)) t) ())
        ($k-note-builtins (cdr (cdr bs)))))))
($k-note-builtins ($env-bindings $k-global))

(def $k-own-name-p (lambda (name)
  (let ((s (princ-to-string name)))
    (and (< 1 (string-length* s)) ($atom-equal (substring s 0 2) "$K")))))
(def $k-note-omitted (lambda (bs)
  (if ($k-null bs) ()
      (let ((name (car bs)))
        (cond (($k-own-name-p name) (sethash $k-omitted name $k-omitted))
              (($k-memq name $k-special-names)
               (sethash $k-omitted name (car (cdr bs))))
              (t ()))
        ($k-note-omitted (cdr (cdr bs)))))))
($k-note-omitted ($env-bindings $k-global))
