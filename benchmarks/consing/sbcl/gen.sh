#!/bin/bash
# Writes the SBCL edition to stdout: prelude + the Lamedh source, with
# Lamedh's DEF spelled DEFPARAMETER and DROP-BIG followed by a full GC.
HERE="$(cd "$(dirname "$0")" && pwd)"
cat "$HERE/prelude.lisp"
sed -e 's/^(def \*/(defparameter */' \
    -e 's/^(defun drop-big () (setq \*big\* nil)).*/(defun drop-big () (setq *big* nil) (sb-ext:gc :full t))/' \
    "$HERE/../lisp/consing.lisp"
