/-!
# The library primitives (names)

The primitives that the Skin (`skin/skin.lisp`, #1017) calls and cannot
derive from the D3 ones: strings, integer division and bits, hash tables,
arrays, records, condition access and output (#1018), and the rounding,
square root, character and reading operations of #1019, `wrap` and
`unwrap` (#776), the conversions between integer types (#821), and the step
budget (#809). Those that the
library uses are marked `core` in `docs/kernel-inventory.tsv`. `$KIND-OF`, `STRING->CODES`,
`CODES->STRING`, `$RECORD-NEW`, `$WRITE-STRING` and `$ROUND` have no counterpart of
that name in the reference: each is the smaller operation from which the
Skin defines several of the reference's.

`KPrim` is kept apart from `Prim`'s own constructors because its members
share one shape: none evaluates anything or reads the current environment,
and each acts on the store in one of the few ways of `KOut` (`Lamedh.Primitives`).
-/
namespace Lamedh

inductive KPrim where
  | intern
  | kindOf
  | concat
  | substring
  | stringLength
  | stringCodes
  | codesString
  | princText
  | prin1Text
  | quotient
  | mod
  | remainder
  | gt
  | logand
  | logior
  | logxor
  | ash
  | lognot
  | rot
  | makeTable
  | gethash
  | sethash
  | remhash
  | keys
  | array
  | fetch
  | store
  | arrayLength
  | recordNew
  | recordBrand
  | recordFields
  | makeError
  | errorMessage
  | errorData
  | errorClass
  | makeNativeError
  | write
  | round
  | sqrt
  | float
  | float32
  | convert
  | makeChar
  | stringNumber
  | readString
  | typedArray
  | readAll
  | readPositioned
  | libm
  | functionInfo
  | envBindings
  | envTable
  | fencedP
  | maskAllows
  | internExact
  | wrap
  | unwrap
  | scan
  | late
  | takesForms
  | operator
  | matchOperands
  | operandsTree
  | source
  | atomEqual
  | fuelSet
  | fuelRemaining
  | payer
  | charge
  | prices
  | budgetEnter
  | budgetLeave
  | size
deriving Repr, DecidableEq

/-- Every library primitive, in a fixed order. -/
def KPrim.all : List KPrim :=
  [.intern, .kindOf, .concat, .substring, .stringLength, .stringCodes,
   .codesString, .princText, .prin1Text, .quotient, .mod, .remainder,
   .gt, .logand, .logior, .logxor, .ash, .lognot, .rot, .makeTable,
   .gethash, .sethash, .remhash, .keys, .array, .fetch,
   .store, .arrayLength, .recordNew, .recordBrand, .recordFields, .makeError,
   .errorMessage, .errorData, .errorClass, .makeNativeError, .write, .round, .sqrt, .float, .float32, .convert, .makeChar,
   .stringNumber, .readString, .typedArray, .readAll, .readPositioned, .libm,
   .functionInfo, .envBindings, .envTable, .fencedP, .maskAllows, .internExact,
   .wrap, .unwrap, .scan, .late, .takesForms, .operator, .matchOperands, .operandsTree, .source, .atomEqual,
   .fuelSet, .fuelRemaining, .payer, .charge, .prices, .budgetEnter, .budgetLeave, .size]

/-- The Core text name of a library primitive. -/
def KPrim.name : KPrim → String
  | .intern => "INTERN"
  | .kindOf => "$KIND-OF"
  | .concat => "CONCAT"
  | .substring => "SUBSTRING"
  | .stringLength => "STRING-LENGTH*"
  | .stringCodes => "STRING->CODES"
  | .codesString => "CODES->STRING"
  | .princText => "PRINC-TO-STRING"
  | .prin1Text => "PRIN1-TO-STRING"
  | .quotient => "/"
  | .mod => "MOD"
  | .remainder => "REMAINDER"
  | .gt => ">"
  | .logand => "LOGAND"
  | .logior => "LOGIOR"
  | .logxor => "LOGXOR"
  | .ash => "ASH"
  | .lognot => "LOGNOT"
  | .rot => "ROT"
  | .makeTable => "MAKE-HASH-TABLE"
  | .gethash => "GETHASH"
  | .sethash => "SETHASH"
  | .remhash => "REMHASH"
  | .keys => "KEYS"
  | .array => "ARRAY"
  | .fetch => "FETCH"
  | .store => "STORE"
  | .arrayLength => "ARRAY-LENGTH*"
  | .recordNew => "$RECORD-NEW"
  | .recordBrand => "RECORD-BRAND"
  | .recordFields => "RECORD-FIELDS"
  | .makeError => "MAKE-ERROR"
  | .errorMessage => "ERROR-MESSAGE"
  | .errorData => "ERROR-DATA"
  | .errorClass => "ERROR-CLASS"
  | .makeNativeError => "$MAKE-NATIVE-ERROR"
  | .write => "$WRITE-STRING"
  | .round => "$ROUND"
  | .sqrt => "SQRT"
  | .float => "FLOAT"
  | .float32 => "FLOAT32"
  | .convert => "$INT-CONVERT"
  | .makeChar => "MAKE-CHAR"
  | .stringNumber => "STRING->NUMBER"
  | .readString => "READ-FROM-STRING"
  | .internExact => "$INTERN-EXACT"
  | .typedArray => "TYPED-ARRAY"
  | .readAll => "$READ-ALL"
  | .readPositioned => "$READ-POSITIONED"
  | .libm => "$LIBM"
  | .functionInfo => "$FUNCTION-INFO"
  | .envBindings => "$ENV-BINDINGS"
  | .envTable => "$ENV-TABLE"
  | .fencedP => "$FENCED-P"
  | .maskAllows => "CAPABILITY-MASK-ALLOWS-P"
  | .wrap => "WRAP"
  | .unwrap => "UNWRAP"
  | .scan => "$SCAN"
  | .late => "$LATE-P"
  | .takesForms => "$TAKES-FORMS-P"
  | .operator => "$OPERATOR"
  | .matchOperands => "$MATCH-OPERANDS"
  | .operandsTree => "$OPERANDS-TREE"
  | .source => "$SOURCE"
  | .atomEqual => "$ATOM-EQUAL"
  | .fuelSet => "KERNEL-FUEL-SET!"
  | .fuelRemaining => "KERNEL-FUEL-REMAINING"
  | .payer => "$PAY-AS"
  | .charge => "$CHARGE"
  | .prices => "$PRICES!"
  | .budgetEnter => "$BUDGET-ENTER"
  | .budgetLeave => "$BUDGET-LEAVE"
  | .size => "$SIZE"

/-- The library primitive a name denotes, if it is one of these. -/
def KPrim.ofName : String → Option KPrim
  | "INTERN" => some .intern
  | "$KIND-OF" => some .kindOf
  | "CONCAT" => some .concat
  | "SUBSTRING" => some .substring
  | "STRING-LENGTH*" => some .stringLength
  | "STRING->CODES" => some .stringCodes
  | "CODES->STRING" => some .codesString
  | "PRINC-TO-STRING" => some .princText
  | "PRIN1-TO-STRING" => some .prin1Text
  | "/" => some .quotient
  | "MOD" => some .mod
  | "REMAINDER" => some .remainder
  | ">" => some .gt
  | "LOGAND" => some .logand
  | "LOGIOR" => some .logior
  | "LOGXOR" => some .logxor
  | "ASH" => some .ash
  | "LOGNOT" => some .lognot
  | "ROT" => some .rot
  | "MAKE-HASH-TABLE" => some .makeTable
  | "GETHASH" => some .gethash
  | "SETHASH" => some .sethash
  | "REMHASH" => some .remhash
  | "KEYS" => some .keys
  | "ARRAY" => some .array
  | "FETCH" => some .fetch
  | "STORE" => some .store
  | "ARRAY-LENGTH*" => some .arrayLength
  | "$RECORD-NEW" => some .recordNew
  | "RECORD-BRAND" => some .recordBrand
  | "RECORD-FIELDS" => some .recordFields
  | "MAKE-ERROR" => some .makeError
  | "ERROR-MESSAGE" => some .errorMessage
  | "ERROR-DATA" => some .errorData
  | "ERROR-CLASS" => some .errorClass
  | "$MAKE-NATIVE-ERROR" => some .makeNativeError
  | "$WRITE-STRING" => some .write
  | "$ROUND" => some .round
  | "SQRT" => some .sqrt
  | "FLOAT" => some .float
  | "FLOAT32" => some .float32
  | "$INT-CONVERT" => some .convert
  | "MAKE-CHAR" => some .makeChar
  | "STRING->NUMBER" => some .stringNumber
  | "READ-FROM-STRING" => some .readString
  | "$INTERN-EXACT" => some .internExact
  | "TYPED-ARRAY" => some .typedArray
  | "$READ-ALL" => some .readAll
  | "$READ-POSITIONED" => some .readPositioned
  | "$LIBM" => some .libm
  | "$FUNCTION-INFO" => some .functionInfo
  | "$ENV-BINDINGS" => some .envBindings
  | "$ENV-TABLE" => some .envTable
  | "$FENCED-P" => some .fencedP
  | "CAPABILITY-MASK-ALLOWS-P" => some .maskAllows
  | "WRAP" => some .wrap
  | "UNWRAP" => some .unwrap
  | "$SCAN" => some .scan
  | "$LATE-P" => some .late
  | "$TAKES-FORMS-P" => some .takesForms
  | "$OPERATOR" => some .operator
  | "$MATCH-OPERANDS" => some .matchOperands
  | "$OPERANDS-TREE" => some .operandsTree
  | "$SOURCE" => some .source
  | "$ATOM-EQUAL" => some .atomEqual
  | "KERNEL-FUEL-SET!" => some .fuelSet
  | "KERNEL-FUEL-REMAINING" => some .fuelRemaining
  | "$PAY-AS" => some .payer
  | "$CHARGE" => some .charge
  | "$PRICES!" => some .prices
  | "$BUDGET-ENTER" => some .budgetEnter
  | "$BUDGET-LEAVE" => some .budgetLeave
  | "$SIZE" => some .size
  | _ => none

end Lamedh
