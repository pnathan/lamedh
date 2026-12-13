;;; app.lisp -- the http-server example's application: routes, middleware
;;; and handlers. Nothing here opens a socket; server.lisp binds it to
;;; 127.0.0.1:8080 and main.lisp exercises it over loopback.
;;;
;;; The shape is the usual one for HTTP/1.1 servers:
;;;
;;;   a HANDLER is a function from a request to a response
;;;   (http:request-* reads a request; http:respond builds a response);
;;;   a MIDDLEWARE is a function from a handler to a handler;
;;;   the ROUTER is a handler built from a table of routes.

(require 'http)
(require 'json)
(require 'url)
(require 'os)

;;; ---- responses -----------------------------------------------------------

(defun text-response (status body)
  "A plain-text response."
  (http:respond status
    :headers (list (cons "Content-Type" "text/plain; charset=utf-8"))
    :body body))

(defun fill-object! (table kvs)
  (if (null kvs)
    table
    (progn
      (put! table (car kvs) (cadr kvs))
      (fill-object! table (cddr kvs)))))

(defun object (&rest kvs)
  "A JSON object (a hash table) from alternating keys and values:
(object \"a\" 1 \"b\" 2) stringifies as {\"a\":1,\"b\":2}."
  (fill-object! (make-hash-table) kvs))

(defun json-response (status value)
  "VALUE serialized as an application/json response."
  (http:respond status
    :headers (list (cons "Content-Type" "application/json"))
    :body (json:stringify value)))

(defun with-header (resp name value)
  "RESP with one more header."
  (http:respond (http:response-status resp)
    :headers (cons (cons name value) (http:response-headers resp))
    :body (http:response-body resp)
    :reason (http:response-reason resp)))

;;; ---- routing -------------------------------------------------------------
;;;
;;; A route is (METHOD PATTERN HANDLER). PATTERN is a path such as
;;; "/hello/:name"; a segment that starts with ":" captures the request's
;;; segment at that position. HANDLER receives the request and an alist of
;;; captures, (("name" . "ada")).

(defun path-segments (path)
  "\"/hello/ada/\" -> (\"hello\" \"ada\")."
  (remove-if #'string-empty-p (string-split path "/")))

(defun capture-p (segment)
  (and (> (string-length* segment) 1) (equal (substring segment 0 1) ":")))

(defun match-segments (pattern segments captures)
  "(MATCHED . captures) if SEGMENTS fit PATTERN, else NIL."
  (cond
    ((and (null pattern) (null segments)) (cons 'matched (reverse captures)))
    ((or (null pattern) (null segments)) nil)
    ((capture-p (car pattern))
      (match-segments (cdr pattern) (cdr segments)
        (cons (cons (substring (car pattern) 1 (string-length* (car pattern)))
            (url:decode-path-segment (car segments)))
          captures)))
    ((equal (car pattern) (car segments))
      (match-segments (cdr pattern) (cdr segments) captures))
    (t nil)))

(defun dispatch (routes req segments path-seen)
  (if (null routes)
    (if path-seen
      (json-response 405 (object "error" "method not allowed"))
      (json-response 404 (object "error" "not found" "path" (http:request-path req))))
    (let* ((route (car routes))
        (hit (match-segments (path-segments (cadr route)) segments nil)))
      (if (and hit (equal (car route) (http:request-method req)))
        (funcall (caddr route) req (cdr hit))
        (dispatch (cdr routes) req segments (or path-seen hit))))))

(defun make-router (routes)
  "A handler that sends each request to the first route whose method and
pattern match it: 404 when no pattern matches the path, 405 when one does
but not with this method."
  (lambda (req)
    (dispatch routes req (path-segments (http:request-path req)) nil)))

;;; ---- middleware ----------------------------------------------------------

(defvar *log-sink*
  (lambda (line) (ports:write-string! (ports:stderr) (concat line "\n")))
  "Where WRAP-LOGGING writes its lines. main.lisp replaces it to read them.")

(defun peer-string (req)
  (let ((peer (http:request-peer-addr req)))
    (if peer (net:address->string peer) "-")))

(defun wrap-logging (handler)
  "One line per request: peer, method, target, status, elapsed microseconds."
  (lambda (req)
    (let* ((start (os:monotonic-nanos))
        (resp (funcall handler req))
        (micros (/ (- (os:monotonic-nanos) start) 1000)))
      (funcall *log-sink*
        (format nil "~a ~a ~a ~a ~aus"
          (peer-string req) (http:request-method req)
          (http:request-target req) (http:response-status resp) micros))
      resp)))

(defun wrap-errors (handler)
  "A handler error becomes a JSON 500. The condition's message is logged,
never sent to the client."
  (lambda (req)
    (handler-case (funcall handler req)
      (error (e)
        (funcall *log-sink* (concat "handler error: " (error-message e)))
        (json-response 500 (object "error" "internal server error"))))))

(def request-counter 0)

(defun wrap-server-headers (handler)
  "Adds Server and X-Request-Id headers to every response."
  (lambda (req)
    (setq request-counter (+ request-counter 1))
    (with-header (with-header (funcall handler req) "Server" "lamedh-example")
      "X-Request-Id" (princ-to-string request-counter))))

(defun wrap-all (handler middlewares)
  "HANDLER wrapped by MIDDLEWARES; the first one listed is outermost."
  (if (null middlewares)
    handler
    (funcall (car middlewares) (wrap-all handler (cdr middlewares)))))

;;; ---- handlers ------------------------------------------------------------

(def visit-count 0)

(defun index-handler (req captures)
  (text-response 200 (concat "Lamedh HTTP example. Try GET /hello/NAME?greeting=Hi, "
      "GET or POST /api/counter, POST /api/echo.\n")))

(defun hello-handler (req captures)
  (let* ((query (http:request-query req))
      (params (if query (url:parse-query query) nil))
      (greeting (or (cdr (assoc "greeting" params)) "Hello")))
    (text-response 200 (concat greeting ", " (cdr (assoc "name" captures)) "!\n"))))

(defun counter-handler (req captures)
  (json-response 200 (object "count" visit-count)))

(defun increment-handler (req captures)
  (setq visit-count (+ visit-count 1))
  (json-response 201 (object "count" visit-count)))

(defun echo-handler (req captures)
  (let ((parsed (handler-case (cons 'ok (http:collect-json (http:request-body req)))
          (error (e) (cons 'bad (error-message e))))))
    (if (eq (car parsed) 'ok)
      (json-response 200 (object "received" (cdr parsed)))
      (json-response 400 (object "error" "request body is not JSON")))))

(defun fail-handler (req captures)
  (error "this handler always fails"))

(def routes
  (list (list "GET" "/" #'index-handler)
    (list "GET" "/hello/:name" #'hello-handler)
    (list "GET" "/api/counter" #'counter-handler)
    (list "POST" "/api/counter" #'increment-handler)
    (list "POST" "/api/echo" #'echo-handler)
    (list "GET" "/api/fail" #'fail-handler)))

(def app
  (wrap-all (make-router routes)
    (list #'wrap-logging #'wrap-server-headers #'wrap-errors)))
