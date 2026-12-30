;;; TEXT module — the explicit String <-> UTF-8 byte-array boundary
;;; (issue #254, epic #253; bytes became `u8` elements in #818).
;;;
;;; WHY A MODULE: lib/14-strings.lisp is the flat Prelude surface completed
;;; by #147 and #254 — it stays exactly as it is. UTF-8 encode/decode is a
;;; genuinely NEW text facility layered on top of it, not a completion of an
;;; existing flat name, so per the epic #253 namespace ruling it lives under
;;; a module (lib/27-modules.lisp: DEFMODULE / WITH-MODULE) instead of
;;; growing the flat namespace further. Call it qualified (TEXT:STRING->UTF8)
;;; or `(import text)` to bind the unqualified names.
;;;
;;; REPRESENTATION (fixed by the epic, do not change): Unicode text lives
;;; only in STRING; a single Unicode character is a one-character STRING. A
;;; byte is a `u8` (issue #821), never a character: on this host the
;;; language-level byte vector is a dense u8 array (one u8 per element);
;;; hosts without typed arrays still use an ordinary array of CHARs there.
;;; These three functions are the explicit (never implicit/coercive)
;;; crossing between STRING and that byte vector, and the byte vector is
;;; accepted in both shapes by every byte consumer.
;;;
;;; The three kernel primitives this wraps (STRING->UTF8*, UTF8->STRING*,
;;; UTF8->STRING-LOSSY*) live in Rust because Unicode validation and byte
;;; conversion are representation-access work the Lisp layer cannot do
;;; efficiently or correctly on its own; see src/evaluator/builtins_core.rs.
;;; No capability is required: these are pure data transforms with no host
;;; side effect.
;;;
;;; REQUIRE-ABLE (issue #256): TEXT is one of the optional embedded modules
;;; -- `(require 'text)` on a `with_prelude()` environment loads exactly this
;;; file. It requires 'modules first because DEFMODULE/WITH-MODULE are
;;; themselves an optional library now (lib/27-modules.lisp), not Prelude.
;;; `with_stdlib()` still loads this file unconditionally, unchanged.

(require 'modules)

;;; Whether this host has dense u8 arrays (`(typed-array n 'u8)`, issue #821),
;;; probed once when the file loads. Hosts without them (sbcl,
;;; lamedh-asm) still give characters as bytes there.
(def $u8-arrays-p (errorset '(typed-array 0 'u8)))

(defun $make-bytes (n)
  "A new byte array of N elements, to be filled."
  (if $u8-arrays-p (typed-array n 'u8) (make-array n)))

(defun $bytes-from-codes (codes)
  "Build a byte array from CODES, a list of integers 0-255: a dense u8
array where the host has them (issue #818/#821), otherwise an ordinary
array whose elements are the chars of those codes."
  (if $u8-arrays-p
      ;; A port over the integers gives them back as bytes: no Lisp loop.
      (port-read-bytes* (port-open-input-bytes* (list->array codes))
                        (length codes))
      (list->array (mapcar #'make-char codes))))

(defmodule text
  (:export string->utf8 utf8->string utf8->string-lossy))

(with-module text

  (defun string->utf8 (s)
    "Return the exact UTF-8 bytes of string S as a fresh byte array: a
dense u8 array on this host (one u8 per element), an ordinary array of
CHARs on hosts without typed arrays. Inverse of UTF8->STRING for any S
(round-trips exactly; every Lisp STRING is valid Unicode)."
    (string->utf8* s))

  (defun utf8->string (bytes)
    "Decode BYTES (a u8 array, or an ordinary array whose elements are
bytes: u8 values, chars or integers 0-255) as UTF-8 and return the
resulting STRING. Signals a descriptive error naming the offending byte
offset if BYTES is not well-formed UTF-8; use UTF8->STRING-LOSSY when
replacement-character decoding is wanted instead of an error."
    (utf8->string* bytes))

  (defun utf8->string-lossy (bytes)
    "Decode BYTES (a u8 array, or an ordinary array of bytes) as UTF-8,
substituting the Unicode replacement character (U+FFFD) for any invalid
byte sequence instead of signalling an error."
    (utf8->string-lossy* bytes)))

(provide 'text '(text:string->utf8 text:utf8->string text:utf8->string-lossy))
