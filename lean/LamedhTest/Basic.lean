import Lamedh

/-! Executable checks (`#guard`) and proofs of `Lamedh.Spec` statements. -/
namespace LamedhTest

theorem auditSelfTest : Lamedh.Spec.AuditSelfTest := fun _ => rfl

#guard 1 + 1 == 2

end LamedhTest
