;;; The library files that skin/world.txt loads are the Prelude, so
;;; (require 'prelude) does nothing, as in the Rust host.
($require-mark-loaded! 'prelude "embedded (prelude)")
($require-mark-loaded! 'protocols "embedded (prelude)")
