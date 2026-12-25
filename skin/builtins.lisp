;;; The last file of the Skin: what is bound now is a builtin of the reference,
;;; to DESCRIBE.

(def $k-note-builtins (lambda (bs)
  (if (null bs) ()
      (progn
        (if (functionp (car (cdr bs))) (sethash $k-builtins (car (cdr bs)) t) ())
        ($k-note-builtins (cdr (cdr bs)))))))
($k-note-builtins ($env-bindings $k-global))
