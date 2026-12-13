;;; server.lisp -- serve the http-server example on 127.0.0.1:8080.
;;;
;;; Run:  cargo run -- examples/http-server/server.lisp          (port 8080)
;;;       cargo run -- examples/http-server/server.lisp 9090     (another port)
;;; Then: curl -i http://127.0.0.1:8080/hello/ada
;;;       curl -i -X POST -d '{"x":1}' http://127.0.0.1:8080/api/echo
;;;
;;; Needs the NET-LISTEN capability, which the CLI grants by default; under
;;; --sandbox add --capability NET-LISTEN. One connection is served at a time
;;; (lib/40-http.lisp serves keep-alive connections serially). Stop it with
;;; Ctrl-C.

(include "app.lisp")

(def port (if *ARGV* (parse-integer (car *ARGV*)) 8080))

(def listener (tcp:listen "127.0.0.1" port))
(funcall *log-sink*
  (concat "listening on http://" (net:address->string (tcp:local-addr listener)) "/"))
(http:serve listener app)
