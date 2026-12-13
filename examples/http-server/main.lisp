;;; http-server -- an HTTP/1.1 server with routes, path captures, query
;;; strings, JSON bodies and a middleware stack (request logging, response
;;; headers, error capture). The application is in app.lisp.
;;;
;;; Serve it on 127.0.0.1:8080:   cargo run -- examples/http-server/server.lisp
;;; Self-check (this file):       cargo run -- examples/http-server/main.lisp
;;;
;;; This file opens a listener on an ephemeral loopback port and drives every
;;; route through the real server code path: it writes a raw request on a TCP
;;; connection, lets HTTP:SERVE-ONE! accept and answer it, then reads the
;;; reply. Client and server share one thread, which works because the
;;; request and reply each fit in the socket buffers. Needs NET-LISTEN and
;;; NET-CONNECT (granted by the CLI by default).

(include "app.lisp")

;; Collect log lines instead of writing them to stderr.
(def log-lines nil)
(setq *log-sink* (lambda (line) (setq log-lines (cons line log-lines))))

(def listener (tcp:listen "127.0.0.1" 0))
(def listener-port (net:address-port (tcp:local-addr listener)))

(defun exchange (method target body)
  "Send one request with Connection: close, serve it, return the raw reply."
  (let ((conn (tcp:connect "127.0.0.1" listener-port 5000))
      (bytes (if body (text:string->utf8 body) nil)))
    (ports:write-string! conn (concat method " " target " HTTP/1.1\r\n"
        "Host: 127.0.0.1\r\n"
        "Connection: close\r\n"
        (if body
          (concat "Content-Type: application/json\r\n"
            "Content-Length: "
            (princ-to-string (array-length* bytes)) "\r\n")
          "")
        "\r\n"))
    (if body (ports:write-bytes! conn bytes) nil)
    (ports:flush! conn)
    (http:serve-one! listener app)
    (let ((reply (text:utf8->string (ports:read-all-bytes! conn))))
      (ports:close! conn)
      reply)))

(defun reply-status (reply)
  (parse-integer (substring reply 9 12)))

(defun reply-body (reply)
  (let ((at (string-index-of reply (concat "\r\n" "\r\n"))))
    (substring reply (+ at 4) (string-length* reply))))

(defun reply-json (reply)
  (json:parse (reply-body reply)))

(def failures 0)

(defun check (label ok)
  (if ok
    (format t "ok    ~a~%" label)
    (progn (setq failures (+ failures 1))
      (format t "FAIL  ~a~%" label))))

;;; routes

(def r (exchange "GET" "/" nil))
(check "GET / is 200 text" (and (= (reply-status r) 200)
    (contains-p r "Content-Type: text/plain")))

(def r (exchange "GET" "/hello/ada" nil))
(check "GET /hello/ada greets" (equal (reply-body r) "Hello, ada!\n"))

(def r (exchange "GET" "/hello/Ada%20L?greeting=Shalom" nil))
(check "path capture is decoded; query string is read"
  (equal (reply-body r) "Shalom, Ada L!\n"))

(def r (exchange "GET" "/api/counter" nil))
(check "GET /api/counter starts at 0" (= (gethash (reply-json r) "count") 0))

(exchange "POST" "/api/counter" nil)
(def r (exchange "POST" "/api/counter" nil))
(check "POST /api/counter increments, 201"
  (and (= (reply-status r) 201) (= (gethash (reply-json r) "count") 2)))

(def r (exchange "POST" "/api/echo" "{\"n\":7,\"tags\":[\"a\",\"b\"]}"))
(def echoed (gethash (reply-json r) "received"))
(check "POST /api/echo returns the JSON it got"
  (and (= (reply-status r) 200)
    (= (gethash echoed "n") 7)
    (= (array-length* (gethash echoed "tags")) 2)
    (equal (aref (gethash echoed "tags") 1) "b")))

(def r (exchange "POST" "/api/echo" "not json"))
(check "POST /api/echo with a bad body is 400" (= (reply-status r) 400))

(def r (exchange "GET" "/nowhere" nil))
(check "unknown path is 404" (= (reply-status r) 404))

(def r (exchange "DELETE" "/api/counter" nil))
(check "known path, wrong method is 405" (= (reply-status r) 405))

;;; middleware

(def r (exchange "GET" "/api/fail" nil))
(check "a handler error becomes a JSON 500"
  (and (= (reply-status r) 500)
    (equal (gethash (reply-json r) "error") "internal server error")))
(check "the error message stays out of the reply"
  (not (contains-p r "always fails")))
(check "the error message is logged"
  (member "handler error: this handler always fails" log-lines))

(check "every reply carries Server and X-Request-Id"
  (and (contains-p r "Server: lamedh-example") (contains-p r "X-Request-Id: ")))

(defun logged-p (fragment)
  (find-if (lambda (line) (contains-p line fragment)) log-lines))

(check "the logger records method, target and status"
  (and (logged-p "GET /hello/ada 200")
    (logged-p "POST /api/counter 201")
    (logged-p "DELETE /api/counter 405")
    (logged-p "GET /api/fail 500")))
(check "one log line per request, plus the error line"
  (= (length log-lines) 12))

(tcp:close-listener! listener)

(if (> failures 0)
  (error (concat "http-server: " (princ-to-string failures) " check(s) failed"))
  (format t "http-server: all checks passed~%"))
