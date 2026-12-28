;;; http-server -- a small routed HTTP/1.1 JSON service with middleware.
;;;
;;; Built on the stdlib HTTP module (lib/40-http.lisp): HTTP:SERVE owns the
;;; socket, framing and keep-alive; this program supplies the application
;;; layer a real service needs on top of it:
;;;
;;;   - a ROUTER: (method pattern handler) rows, ":name" path parameters,
;;;     404 for an unknown path, 405 + Allow for a known path with the
;;;     wrong method;
;;;   - MIDDLEWARE as handler -> handler functions, composed outermost
;;;     first: request ids, an access log, and error recovery;
;;;   - JSON request/response helpers over the JSON module;
;;;   - an in-memory todo store with GET/POST/DELETE.
;;;
;;; Serving is serial: HTTP:SERVE handles one connection (every keep-alive
;;; request on it) before accepting the next. Binding needs the NET-LISTEN
;;; capability and nothing else.
;;;
;;; Serve on 127.0.0.1:8080:
;;;   cargo run -- --sandbox -c NET-LISTEN examples/http-server/main.lisp serve
;;; Serve on another port or interface:
;;;   cargo run -- --sandbox -c NET-LISTEN examples/http-server/main.lisp serve 9000 0.0.0.0
;;; Then:
;;;   curl -i localhost:8080/hello/world
;;;   curl -i -X POST -H 'Content-Type: application/json' \
;;;        -d '{"title":"buy milk"}' localhost:8080/todos
;;;
;;; With no arguments the program runs its self-check instead: every route
;;; and middleware is driven in-process, and, when NET-LISTEN and
;;; NET-CONNECT are both granted, again over a real loopback socket on an
;;; ephemeral port.

(require 'http)
(require 'os)

;;; ==== responses ============================================================

(require 'protocols)

(defun text-response (status text)
  (http:respond status
                :headers (list (cons "Content-Type" "text/plain; charset=utf-8"))
                :body text))

(defun json-response (status value)
  (http:respond status
                :headers (list (cons "Content-Type" "application/json"))
                :body (concat (json:stringify value) "\n")))

(defun json-object (pairs)
  "A JSON object (hash table) from an alist of (string . value)."
  (let ((h (make-hash-table)))
    (dolist (p pairs) (put! h (car p) (cdr p)))
    h))

(defun json-error (status message)
  (json-response status (json-object (list (cons "error" message)))))

(defun with-header (resp name value)
  "RESP with header NAME set to VALUE (replacing any earlier value)."
  (http:respond (http:response-status resp)
                :headers (mime:headers-set (http:response-headers resp) name value)
                :body (http:response-body resp)
                :reason (http:response-reason resp)))

;;; ==== requests =============================================================

(defun request-get (req key) (cdr (assoc key req)))

(defun request-put (req key value)
  "REQ with KEY bound to VALUE. Requests are alists, so a prepended pair
shadows any earlier one and every HTTP:REQUEST-* accessor still works."
  (cons (cons key value) req))

(defun path-param (req name) (cdr (assoc name (request-get req ':params))))

(defun query-param (req name)
  (let ((q (http:request-query req)))
    (if q (cdr (assoc name (url:parse-query q))) nil)))

(defun body-text (req) (http:collect-string (http:request-body req)))

(defun json-request-p (req)
  (let ((ct (http:request-header req "Content-Type")))
    (and ct (starts-with-p (string-downcase (string-trim ct)) "application/json"))))

(defun parse-json-or-nil (text)
  (handler-case (json:parse text) (error (e) nil)))

;;; ==== router ===============================================================

(defun path-segments (path)
  (filter (lambda (s) (not (string-empty-p s))) (string-split path "/")))

(defun match-segments (pattern segments params)
  "Match PATTERN segments against path SEGMENTS. Returns (T . params) on a
match -- params an alist of (name . decoded value) for ':name' segments --
or NIL."
  (cond
    ((and (null pattern) (null segments)) (cons t (reverse params)))
    ((or (null pattern) (null segments)) nil)
    ((starts-with-p (car pattern) ":")
     (match-segments (cdr pattern) (cdr segments)
                     (cons (cons (substring (car pattern) 1 (string-length* (car pattern)))
                                 (url:decode-path-segment (car segments)))
                           params)))
    ((equal (car pattern) (car segments))
     (match-segments (cdr pattern) (cdr segments) params))
    (t nil)))

(defun route (method pattern handler)
  (list method (path-segments pattern) handler))

(defun make-router (routes)
  "A handler dispatching on (method, path) over ROUTES (rows from ROUTE).
The first row whose pattern and method both match wins; a path that some
row matches under another method gets 405 with an Allow header; anything
else gets 404."
  (lambda (req)
    (let ((segments (path-segments (http:request-path req)))
          (method (http:request-method req)))
      (labels ((scan (rows allowed)
                 (if (null rows)
                     (if allowed
                         (with-header (json-error 405 "method not allowed")
                                      "Allow" (string-join (reverse allowed) ", "))
                         (json-error 404 (concat "no route for " (http:request-path req))))
                     (let* ((row (car rows))
                            (m (match-segments (cadr row) segments nil)))
                       (cond
                         ((null m) (scan (cdr rows) allowed))
                         ((equal (car row) method)
                          (funcall (caddr row) (request-put req ':params (cdr m))))
                         (t (scan (cdr rows)
                                  (if (member (car row) allowed) allowed
                                      (cons (car row) allowed)))))))))
        (scan routes nil)))))

;;; ==== middleware ===========================================================
;;; A middleware takes the next handler and returns a handler.

(defun compose-middleware (middlewares handler)
  "HANDLER wrapped by MIDDLEWARES; the first element is the outermost."
  (if (null middlewares)
      handler
      (funcall (car middlewares) (compose-middleware (cdr middlewares) handler))))

(def $next-request-id 0)

(defun request-id-middleware (next)
  "Number every request; expose the id to inner handlers as :REQUEST-ID
and to the client as X-Request-Id."
  (lambda (req)
    (setq $next-request-id (+ $next-request-id 1))
    (let ((id (princ-to-string $next-request-id)))
      (with-header (funcall next (request-put req ':request-id id)) "X-Request-Id" id))))

(defun print-log-line (line) (format t "~a~%" line))

(def $log-sink #'print-log-line)

(defun log-line (line) (funcall $log-sink line))

(defun logging-middleware (next)
  "Access log: one line per request -- id, method, target, status,
elapsed microseconds."
  (lambda (req)
    (let* ((start (os:monotonic-nanos))
           (resp (funcall next req))
           (micros (quotient (- (os:monotonic-nanos) start) 1000)))
      (log-line (format nil "[~a] ~a ~a -> ~a (~aus)"
                        (request-get req ':request-id)
                        (http:request-method req)
                        (http:request-target req)
                        (http:response-status resp)
                        micros))
      resp)))

(defun recover-middleware (next)
  "Turn an error escaping the handler into a JSON 500 and log it.
HTTP:SERVE would also answer 500, but it closes the connection and the
access log would never see the status."
  (lambda (req)
    (handler-case (funcall next req)
      (error (e)
        (log-line (format nil "[~a] handler error: ~a"
                          (request-get req ':request-id) (error-message e)))
        (json-error 500 "internal server error")))))

;;; ==== the todo store =======================================================

(def $todos ())        ; newest first
(def $next-todo-id 0)

(defun todo->json (todo)
  (json-object (list (cons "id" (car todo)) (cons "title" (cdr todo)))))

(defun find-todo (id) (assoc id $todos))

(defun todo-id-param (req)
  (parse-integer (path-param req "id")))

;;; ==== handlers =============================================================

(defun index-handler (req)
  (text-response 200
    (concat "lamedh http-server example\n"
            "  GET    /health\n"
            "  GET    /hello/:name\n"
            "  GET    /echo?msg=...\n"
            "  POST   /echo\n"
            "  GET    /todos\n"
            "  POST   /todos        {\"title\": \"...\"}\n"
            "  GET    /todos/:id\n"
            "  DELETE /todos/:id\n"
            "  GET    /boom         (raises; recovered as 500)\n")))

(defun health-handler (req)
  (json-response 200 (json-object (list (cons "status" "ok")))))

(defun hello-handler (req)
  (text-response 200 (concat "Hello, " (path-param req "name") "!\n")))

(defun echo-query-handler (req)
  (let ((msg (query-param req "msg")))
    (if msg
        (text-response 200 (concat msg "\n"))
        (json-error 400 "missing query parameter: msg"))))

(defun echo-body-handler (req)
  (text-response 200 (body-text req)))

(defun list-todos-handler (req)
  (json-response 200 (list->array (mapcar #'todo->json (reverse $todos)))))

(defun create-todo-handler (req)
  (if (not (json-request-p req))
      (json-error 415 "expected Content-Type: application/json")
      (let* ((obj (parse-json-or-nil (body-text req)))
             (title (if (hash-table-p obj) (gethash obj "title") nil)))
        (if (and (stringp title) (not (string-empty-p title)))
            (progn
              (setq $next-todo-id (+ $next-todo-id 1))
              (setq $todos (cons (cons $next-todo-id title) $todos))
              (with-header (json-response 201 (todo->json (car $todos)))
                           "Location" (concat "/todos/" (princ-to-string $next-todo-id))))
            (json-error 400 "body must be a JSON object with a non-empty string \"title\"")))))

(defun get-todo-handler (req)
  (let ((todo (find-todo (todo-id-param req))))
    (if todo
        (json-response 200 (todo->json todo))
        (json-error 404 "no such todo"))))

(defun delete-todo-handler (req)
  (let ((todo (find-todo (todo-id-param req))))
    (if todo
        (progn (setq $todos (remove todo $todos)) (http:respond 204))
        (json-error 404 "no such todo"))))

(defun boom-handler (req)
  (error "deliberate failure from /boom"))

;;; ==== the application ======================================================

(def app
  (compose-middleware
   (list #'request-id-middleware #'logging-middleware #'recover-middleware)
   (make-router
    (list (route "GET"    "/"           #'index-handler)
          (route "GET"    "/health"     #'health-handler)
          (route "GET"    "/hello/:name" #'hello-handler)
          (route "GET"    "/echo"       #'echo-query-handler)
          (route "POST"   "/echo"       #'echo-body-handler)
          (route "GET"    "/todos"      #'list-todos-handler)
          (route "POST"   "/todos"      #'create-todo-handler)
          (route "GET"    "/todos/:id"  #'get-todo-handler)
          (route "DELETE" "/todos/:id"  #'delete-todo-handler)
          (route "GET"    "/boom"       #'boom-handler)))))

(defun serve! (host port)
  (let ((listener (tcp:listen host port)))
    (format t "listening on http://~a/~%"
            (net:address->string (tcp:local-addr listener)))
    (http:serve listener app)))

;;; ==== self-check ===========================================================

(defun check (label ok)
  (if ok nil (error (concat "http-server self-check failed: " label))))

(defun fake-request (method target)
  "A request alist shaped like HTTP:SERVE's, for bodiless in-process calls."
  (let* ((q (string-index-of target "?"))
         (path (if q (substring target 0 q) target))
         (query (if q (substring target (+ q 1) (string-length* target)) nil)))
    (list (cons ':method method) (cons ':target target) (cons ':path path)
          (cons ':query query) (cons ':headers ()) (cons ':version "HTTP/1.1"))))

(defun body-string (resp)
  (let ((b (http:response-body resp))) (if (stringp b) b "")))

(defun self-check-in-process ()
  (let ((r (funcall app (fake-request "GET" "/hello/w%C3%B6rld"))))
    (check "hello status" (= (http:response-status r) 200))
    (check "hello decodes the path parameter"
           (equal (body-string r) "Hello, wörld!\n"))
    (check "request id header" (http:response-header r "X-Request-Id")))
  (let ((r (funcall app (fake-request "GET" "/echo?msg=a%20b"))))
    (check "echo query" (equal (body-string r) "a b\n")))
  (check "echo without msg is 400"
         (= (http:response-status (funcall app (fake-request "GET" "/echo"))) 400))
  (let ((r (funcall app (fake-request "GET" "/health"))))
    (check "health json"
           (equal (gethash (json:parse (body-string r)) "status") "ok")))
  (check "unknown path is 404"
         (= (http:response-status (funcall app (fake-request "GET" "/nope"))) 404))
  (let ((r (funcall app (fake-request "PUT" "/todos"))))
    (check "wrong method is 405" (= (http:response-status r) 405))
    (check "405 lists allowed methods"
           (equal (http:response-header r "Allow") "GET, POST")))
  (check "recover middleware turns an error into 500"
         (= (http:response-status (funcall app (fake-request "GET" "/boom"))) 500)))

(defun raw-exchange (listener port request)
  "Send REQUEST (a complete HTTP/1.1 message with Connection: close) to
PORT on loopback, let HTTP:SERVE-ONE! answer it, and return
(status . body). Single-threaded and deadlock-free: the kernel queues the
connection and buffers the small request until SERVE-ONE! accepts it."
  (let ((client (tcp:connect "127.0.0.1" port)))
    (unwind-protect
        (progn
          (ports:write-string! client request)
          (ports:flush! client)
          (http:serve-one! listener app)
          (let* ((text (text:utf8->string (ports:read-all-bytes! client)))
                 (split (string-index-of text "\r\n\r\n"))
                 (status-line (substring text 0 (string-index-of text "\r\n"))))
            (cons (parse-integer (substring status-line 9 12))
                  (substring text (+ split 4) (string-length* text)))))
      (ports:close! client))))

(defun post-request (path content-type body)
  (concat "POST " path " HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n"
          "Content-Type: " content-type "\r\n"
          "Content-Length: " (princ-to-string (array-length* (text:string->utf8 body)))
          "\r\n\r\n" body))

(defun get-request (method path)
  (concat method " " path " HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"))

(defun self-check-loopback ()
  (let* ((listener (tcp:listen "127.0.0.1" 0))
         (port (net:address-port (tcp:local-addr listener))))
    (unwind-protect
        (progn
          (let ((r (raw-exchange listener port (post-request "/echo" "text/plain" "ping"))))
            (check "POST /echo over a socket"
                   (and (= (car r) 200) (equal (cdr r) "ping"))))
          (let ((r (raw-exchange listener port
                                 (post-request "/todos" "application/json" "{\"title\":\"buy milk\"}"))))
            (check "POST /todos creates" (= (car r) 201))
            (check "created todo echoes its title"
                   (equal (gethash (json:parse (cdr r)) "title") "buy milk")))
          (check "POST /todos rejects a non-JSON content type"
                 (= (car (raw-exchange listener port (post-request "/todos" "text/plain" "x"))) 415))
          (check "POST /todos rejects a body without a title"
                 (= (car (raw-exchange listener port
                                       (post-request "/todos" "application/json" "{\"x\":1}")))
                    400))
          (let ((r (raw-exchange listener port (get-request "GET" "/todos"))))
            (check "GET /todos lists one todo"
                   (= (array-length* (json:parse (cdr r))) 1)))
          (let ((id (car (car $todos))))
            (check "GET /todos/:id"
                   (= (car (raw-exchange listener port
                                         (get-request "GET" (concat "/todos/" (princ-to-string id)))))
                      200))
            (check "DELETE /todos/:id"
                   (= (car (raw-exchange listener port
                                         (get-request "DELETE" (concat "/todos/" (princ-to-string id)))))
                      204))
            (check "deleted todo is gone"
                   (= (car (raw-exchange listener port
                                         (get-request "GET" (concat "/todos/" (princ-to-string id)))))
                      404))))
      (tcp:close-listener! listener))))

(defun self-check ()
  (let ((lines ()))
    (setq $log-sink (lambda (line) (setq lines (cons line lines))))
    (unwind-protect
        (progn
          (self-check-in-process)
          ;; 7 requests plus the recovered error's own line.
          (check "access log: one line per in-process request" (= (length lines) 8))
          (check "access log records the recovered 500"
                 (find-if (lambda (l) (contains-p l "GET /boom -> 500")) lines))
          (if (and (feature-enabled-p "NET-LISTEN") (feature-enabled-p "NET-CONNECT"))
              (progn (self-check-loopback)
                     (check "access log: one line per loopback request" (= (length lines) 16))
                     (print "http-server: loopback checks passed"))
              (print "http-server: loopback checks skipped (grant NET-LISTEN and NET-CONNECT)")))
      (setq $log-sink #'print-log-line))
    (print "http-server: self-check passed")))

;;; ==== entry point ==========================================================

(defun port-arg (s)
  (let ((n (parse-integer s)))
    (if (and n (>= n 0) (<= n 65535)) n (error (concat "not a port number: " s)))))

(if (and *ARGV* (equal (car *ARGV*) "serve"))
    (serve! (if (caddr *ARGV*) (caddr *ARGV*) "127.0.0.1")
            (if (cadr *ARGV*) (port-arg (cadr *ARGV*)) 8080))
    (self-check))
