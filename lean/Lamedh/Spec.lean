/-!
# Theorem statements

Each required theorem is stated here as a `def NAME : Prop`, and listed in
`lean/theorems.txt` with the name of the theorem that proves it. The audit
(`lean/scripts/Audit.lean`) checks that the proof's type is exactly the
statement, so a proof cannot pass by weakening the statement.

This directory is a guarded path: statements are written or changed only
with a maintainer's `guard-change` label. Proofs live elsewhere in `Lamedh/`.
-/
namespace Lamedh.Spec

/-- Placeholder statement that keeps the audit pipeline exercised until
the first real theorem lands. Remove when the first stage-2 theorem is added. -/
def AuditSelfTest : Prop := ∀ n : Nat, n + 0 = n

end Lamedh.Spec
