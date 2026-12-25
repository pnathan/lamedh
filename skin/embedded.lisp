;;; The library files that skin/world.txt loads after this one are part of the
;;; world, so a (require 'NAME) for one of them does nothing, as in the Rust
;;; host.
($require-mark-loaded! 'hm-check "embedded")
($require-mark-loaded! 'condensation "embedded")
($require-mark-loaded! 'modules "embedded")
($require-mark-loaded! 'variants "embedded")
($require-mark-loaded! 'types "embedded")
($require-mark-loaded! 'protocols "embedded")
