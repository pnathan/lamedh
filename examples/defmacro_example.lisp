; This is an example of defmacro.
; It defines an `if-not` macro that is the opposite of `if`.

(defmacro if-not (condition true-branch false-branch)
  `(if (not ,condition)
       ,true-branch
       ,false-branch))

(print (if-not (= 1 2)
         (concat "1 is not " "equal to 2")
         (concat "1 is " "equal to 2")))
