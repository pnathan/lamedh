#!/bin/bash
cd /home/user/vibe/lamedh
BIN="$1"
i=0
while IFS= read -r e; do
  i=$((i+1))
  printf '=== [%d] %s\n' "$i" "$e"
  "$BIN" -s "$e" 2>&1 || true
done <<'EOF'
(car 5)
(cdr 5)
(5 1 2)
no-such-var
(undefined-fn 1)
(/ 1 0)
(/ 1.0 0)
(mod 5 0)
(expt 2 100)
(ash 1 100)
(fetch (array 1 2 3) 10)
(fetch (array 1 2 3) -1)
(fetch "abc" 9)
(code-char 99999)
(code-char -3)
(defun g (x y) x) (g 1)
(cons 1)
(error "boom")
(error "m" (list 1 2))
(handler-case (error "x") (error (e) (error-message e)))
(with-fuel 100 (defun f (x) (1+ x)) (let loop ((i 0)) (if (< i 100000) (loop (f i)) 0)))
EOF
