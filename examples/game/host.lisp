;; Host vocabulary of examples/game_demo.rs (#426): the natives the Rust host
;; registers, declared so `lamedh --check examples/game/host.lisp
;; examples/game/ai.lisp` can lint the script. Inert at run time. A test keeps
;; this list in step with the `register_fn` calls in game_demo.rs.
(declare-host spawn-entity 5)
(declare-host entity-name 1)
(declare-host entity-x 1)
(declare-host entity-y 1)
(declare-host entity-hp 1)
(declare-host entity-attack 1)
(declare-host entity-alive? 1)
(declare-host entity-distance 2)
(declare-host move-entity! 3)
(declare-host damage! 2)
(declare-host heal! 2)
(declare-host game-log (0 nil))
