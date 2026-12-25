;;; Every line of output must be the reference's (conformance/ports/run-skin.py).
(defmacro $t (f)
  `(progn (prin1 ',f) (princ " => ")
          (print (handler-case ,f (error (c) (list 'error (error-message c)))))))

;; The runner gives no standard input, so READ is at its end here.
($t (read))
($t (read))
($t (read 1))
($t (progn (print "once") (handler-case (read) (error (c) (quote at-end)))))
($t (funcall read))
