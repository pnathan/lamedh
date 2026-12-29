# Background: ACM TOPLAS and PACMPL, 2020–2026

Indexes of two ACM programming-language venues, so we can choose papers to
pull in full from the ACM Digital Library. Reading material, not part of the
language: nothing here is normative and nothing here is loaded or built.

- **TOPLAS** (*ACM Transactions on Programming Languages and Systems*),
  volumes 42 (2020) through 48 (2026): 144 items, 137 with abstracts.
- **PACMPL** (*Proceedings of the ACM on Programming Languages*: POPL, ICFP,
  OOPSLA, PLDI from 2023, and HOPL IV in 2020), volumes 4 (2020) through
  10 (2026): 2,089 papers, 2,088 with abstracts.

Each entry gives title, authors, DOI, article number, date and abstract.

| Year | TOPLAS | PACMPL issues | PACMPL records |
|---|---|---|---|
| 2020 | [vol. 42](toplas/2020.md) | [POPL](pacmpl/2020-POPL.md) · [ICFP](pacmpl/2020-ICFP.md) · [OOPSLA](pacmpl/2020-OOPSLA.md) · [HOPL](pacmpl/2020-HOPL.md) | [2020.json](pacmpl/2020.json) |
| 2021 | [vol. 43](toplas/2021.md) | [POPL](pacmpl/2021-POPL.md) · [ICFP](pacmpl/2021-ICFP.md) · [OOPSLA](pacmpl/2021-OOPSLA.md) | [2021.json](pacmpl/2021.json) |
| 2022 | [vol. 44](toplas/2022.md) | [POPL](pacmpl/2022-POPL.md) · [ICFP](pacmpl/2022-ICFP.md) · [OOPSLA1](pacmpl/2022-OOPSLA1.md) · [OOPSLA2](pacmpl/2022-OOPSLA2.md) | [2022.json](pacmpl/2022.json) |
| 2023 | [vol. 45](toplas/2023.md) | [POPL](pacmpl/2023-POPL.md) · [PLDI](pacmpl/2023-PLDI.md) · [ICFP](pacmpl/2023-ICFP.md) · [OOPSLA1](pacmpl/2023-OOPSLA1.md) · [OOPSLA2](pacmpl/2023-OOPSLA2.md) | [2023.json](pacmpl/2023.json) |
| 2024 | [vol. 46](toplas/2024.md) | [POPL](pacmpl/2024-POPL.md) · [PLDI](pacmpl/2024-PLDI.md) · [ICFP](pacmpl/2024-ICFP.md) · [OOPSLA1](pacmpl/2024-OOPSLA1.md) · [OOPSLA2](pacmpl/2024-OOPSLA2.md) | [2024.json](pacmpl/2024.json) |
| 2025 | [vol. 47](toplas/2025.md) | [POPL](pacmpl/2025-POPL.md) · [PLDI](pacmpl/2025-PLDI.md) · [ICFP](pacmpl/2025-ICFP.md) · [OOPSLA1](pacmpl/2025-OOPSLA1.md) · [OOPSLA2](pacmpl/2025-OOPSLA2.md) | [2025.json](pacmpl/2025.json) |
| 2026 | [vol. 48](toplas/2026.md) | [POPL](pacmpl/2026-POPL.md) · [PLDI](pacmpl/2026-PLDI.md) · [ICFP](pacmpl/2026-ICFP.md) · [OOPSLA1](pacmpl/2026-OOPSLA1.md) · [OOPSLA2](pacmpl/2026-OOPSLA2.md) | [2026.json](pacmpl/2026.json) |

TOPLAS records in one file: [toplas.json](toplas.json).

## Scope and sources

- **Unit is the volume, not the calendar date.** The first issue of each
  volume can appear online the previous year (TOPLAS 42(1) in late 2019;
  PACMPL 4 POPL in December 2019); those are included under the volume's
  year. TOPLAS online-first articles with no volume yet are filed under
  their issue year.
- **Missing abstracts.** The seven TOPLAS items without abstracts are
  editorials and special-section introductions; one PACMPL paper has none
  in either source.
- **Source:** the public Crossref REST API (TOPLAS ISSN 1558-4593, PACMPL
  2475-1421). Abstracts Crossref lacks are filled from OpenAlex when it has
  them. As of 2026-12-16.
- **Cross-check against OpenAlex.** TOPLAS 2020–2026: no article in one
  listing is missing from the other, apart from the five volume 42 issue 1
  items dated 2019. PACMPL by publication year, Crossref vs OpenAlex
  (source `S4210216081`): 2020 166/166, 2021 167/167, 2022 192/191,
  2023 300/298, 2024 365/365, 2025 420/419, 2026 410/409. Crossref is the
  larger in every year, so it is used.
- **Rights.** Titles and abstracts are bibliographic metadata as deposited by
  the publisher with Crossref; the abstracts remain © ACM and their authors and
  are reproduced here only to index the literature. Full texts are in the ACM
  Digital Library and are not reproduced.
- **Regenerate:** `python3 background/topl/fetch.py toplas` and
  `python3 background/topl/fetch.py pacmpl` (optional volume range as two
  more arguments; standard library only).

## Shortlist for Lamedh: TOPLAS

Papers whose abstracts bear on open Lamedh RFCs. The issue numbers say why. A
first pass by title and abstract only; nothing here has been read in full.

### Operatives, code types, first-class environments (#776–#780)

- **A Layered Approach to Intensional Analysis in Type Theory** — Hu, Pientka
  (vol. 46). Contextual `□` types that permit *pattern matching on open code*
  while keeping a sound core. The closest published neighbour to #778's
  `Code ρ τ` vs `Datum` split: an operand that is both inspected and evaluated.
  [10.1145/3707203](https://doi.org/10.1145/3707203)
- **Capturing Types** — Boruch-Gruszecki, Odersky, Lee, Lhoták, Brachthäuser (vol. 45).
  Captured free variables in types; scoped capabilities; effect polymorphism.
  Bears on #777: a second-class environment view is a capability whose capture
  must be tracked. [10.1145/3618003](https://doi.org/10.1145/3618003)
- **Compositional Programming** — Zhang, Sun, Oliveira (vol. 43), and
  **Type-Safe Compilation of Dynamic Inheritance via Merging** — Sun, Huang,
  Oliveira (vol. 47). The merge-operator line whose first-class environment
  calculi (Tan and Oliveira) #778 names as the place to check the
  metatheory. [10.1145/3460228](https://doi.org/10.1145/3460228),
  [10.1145/3765518](https://doi.org/10.1145/3765518)
- **A Typed Intermediate Representation for Dynamic Languages** — Laurent,
  Hain, Křikava, Krynski, Vitek (vol. 48). A typed IR for a language with reflection,
  late binding and delayed evaluation (the Ř line that #780 cites for reified
  environments). Directly relevant to #811's Core and its `dispatch` term.
  [10.1145/3811921](https://doi.org/10.1145/3811921)
- **Two Parametricities Versus Three Universal Types** — Devriese, Patrignani,
  Piessens (vol. 44). Parametricity in the presence of a dynamic type; #778
  needs parametricity in `Code` operands for applicative recovery.
  [10.1145/3539657](https://doi.org/10.1145/3539657)

### Effects and handlers (#808 consequence 3; #779)

- **Scoped Effects, Scoped Operations, and Parameterized Algebraic Theories**
  — Matache, Lindley, Moss, Staton (vol. 47). Operations with delimited scope;
  the algebraic account of a handler-based reading of #779's interpretations.
  [10.1145/3731678](https://doi.org/10.1145/3731678)
- **Polymorphic Iterable Sequential Effect Systems** — Gordon (vol. 43).
  Effect polymorphism where order matters (effect quantales).
  [10.1145/3450272](https://doi.org/10.1145/3450272)
- **Bounded Abstract Effects** — Melicher, Xu, Zhao, Potanin, Aldrich (vol. 44).
  Abstraction and hierarchy for effect labels; capabilities as effects.
  [10.1145/3492427](https://doi.org/10.1145/3492427)
- **Behavioural Equivalence via Modalities for Algebraic Effects** — Simpson,
  Voorneveld (vol. 42). Program equivalence defined by effect-specific
  observations: the shape of #808's missing observational contract.
  [10.1145/3363518](https://doi.org/10.1145/3363518)
- **Context-Dependent Effects and Concurrency in Guarded Interaction Trees** —
  Stepanenko, Nardino, Marionneau, Frumin, Timany, Birkedal (vol. 48). Mechanized reasoning about
  `call/cc`, `shift`/`reset` (Lamedh's `catch`/`throw` and conditions).
  [10.1145/3861008](https://doi.org/10.1145/3861008)
- **Monadic Intersection Types, Relationally, and Ordered** — Galal, Gavazzo,
  Treglia, Vanoni (vol. 47). [10.1145/3777483](https://doi.org/10.1145/3777483)

### Linear, graded and contextual types (#693, #777)

- **Contextual Linear Types for Differential Privacy** — Toro, Darais, Abuah,
  Near, Árquez, Olmedo, Tanter (vol. 45). Grades on context entries; the mechanism a graded
  `Code^q ρ τ` would use. [10.1145/3589207](https://doi.org/10.1145/3589207)
- **Circuit Width Estimation via Effect Typing and Linear Dependency** —
  Colledan, Dal Lago, Vazou (vol. 47).
  [10.1145/3737282](https://doi.org/10.1145/3737282)
- **A Lightweight Formalism for Reference Lifetimes and Borrowing in Rust** —
  Pearce (vol. 43). [10.1145/3443420](https://doi.org/10.1145/3443420)

### Inference and checking (`lib/46-hm-check.lisp`)

- **Omnidirectional type inference for ML: principality any way** — O'Brien,
  Rémy, Scherer (vol. 48). Recovering principality for ML extensions;
  relevant to extending the row-polymorphic checker with `=>` and `Code`.
  [10.1145/3848026](https://doi.org/10.1145/3848026)
- **Generic Bidirectional Typing for Dependent Type Theories** — Felicissimo
  (vol. 47). The checker is bidirectional.
  [10.1145/3715095](https://doi.org/10.1145/3715095)
- **Revisiting Iso-Recursive Subtyping** — Zhou, Zhao, Oliveira (vol. 44).
  [10.1145/3549537](https://doi.org/10.1145/3549537)

### Gradual boundaries and blame (#799)

- **Typed–Untyped Interactions: A Comparative Analysis** — Greenman, Dimoulas,
  Felleisen (vol. 45). [10.1145/3579833](https://doi.org/10.1145/3579833)
- **Navigating Mixed-Typed Migration with Profilers** — Hejduk, Greenman,
  Felleisen, Dimoulas (vol. 48). [10.1145/3785004](https://doi.org/10.1145/3785004)
- **Consistent Subtyping for All** — Xie, Bi, Oliveira, Schrijvers (vol. 42).
  [10.1145/3310339](https://doi.org/10.1145/3310339)
- **Gradualizing the Calculus of Inductive Constructions** — Lennon-Bertrand,
  Maillard, Tabareau, Tanter (vol. 44). The "Fire Triangle of Graduality":
  what gradual typing costs a dependent type theory (internal proofs).
  [10.1145/3495528](https://doi.org/10.1145/3495528)

### Compilation correctness and the erasure invariant (#808, #812, #813)

- **An Extended Account of Trace-relating Compiler Correctness and Secure
  Compilation** — Abate, Blanco, Ciobâcă, Durier, Garg, Hriţcu, Patrignani, Tanter, Thibault
  (vol. 43).
  [10.1145/3460860](https://doi.org/10.1145/3460860)
- **Robustly Safe Compilation, an Efficient Form of Secure Compilation** —
  Patrignani, Garg (vol. 43). [10.1145/3436809](https://doi.org/10.1145/3436809)
- **Denotation-based Compositional Compiler Verification** — Cheng, Wu, Wang,
  Cao (vol. 48). [10.1145/3797874](https://doi.org/10.1145/3797874)
- **Compiling with the Sequent Calculus** — Müller, Binder, Tzschentke,
  Schuster, Ostermann, Brachthäuser (vol. 48). Control effects and mixed evaluation strategies in one
  IR. [10.1145/3845991](https://doi.org/10.1145/3845991)
- **Omnisemantics: Smooth Handling of Nondeterminism** — Charguéraud,
  Chlipala, Erbsen, Gruetter (vol. 45). Semantics style for the Lean
  definitional interpreter (#812). [10.1145/3579834](https://doi.org/10.1145/3579834)
- **Reasoning about a Machine with Local Capabilities** — Skorstengaard,
  Devriese, Birkedal (vol. 42). [10.1145/3363519](https://doi.org/10.1145/3363519)

### Proof and extensibility

- **Observational Equality Meets CIC** — Pujet, Leray, Tabareau (vol. 47).
  [10.1145/3719342](https://doi.org/10.1145/3719342)
- **A Modular Approach to Metatheoretic Reasoning for Extensible Languages** —
  Michaelson, Nadathur, Van Wyk (vol. 47). Metatheory when typing and
  evaluation rules come from independently written extensions; bears on
  user-declared operative types. [10.1145/3731555](https://doi.org/10.1145/3731555)

### Agents and verification

- **Guiding LLM-Based Loop Invariant Synthesis via Feedback on Local Reasoning
  Errors** — Li, Yan, Liu, Di, Zhang (vol. 48). Guess-and-check with a verifier.
  [10.1145/3806652](https://doi.org/10.1145/3806652)

## Shortlist for Lamedh: PACMPL

Found by a keyword pass over all 2,089 titles, then kept on reading the
abstract. Not exhaustive; the per-issue files are the full record.

### Metaprogramming over open code, operatives, `eval` (#776–#780, #808)

- **Mœbius: Metaprogramming Using Contextual Types: The Stage Where System F
  Can Pattern Match on Itself** — Jang, Gélineau, Monnier, Pientka (POPL 2022).
  Contextual modal types for open code that can be both generated and
  analysed by pattern matching. Prior art for #778's `Code ρ τ` and for
  operands that are inspected as well as evaluated.
  [10.1145/3498700](https://doi.org/10.1145/3498700)
- **A Dependent Type Theory for Meta-programming with Intensional Analysis**
  — Hu, Pientka (POPL 2025). DeLaM: layered modal types with recursion on
  open code. [10.1145/3704851](https://doi.org/10.1145/3704851)
- **A Case for First-Class Environments** — Tan, Oliveira (OOPSLA 2024),
  cited by #778. [10.1145/3689800](https://doi.org/10.1145/3689800)
- **Contextual Modal Types for Algebraic Effects and Handlers** — Zyuzin,
  Nanevski (ICFP 2021). Effects tracked by a contextual `□`.
  [10.1145/3473580](https://doi.org/10.1145/3473580)
- **World Age in Julia: Optimizing Method Dispatch in the Presence of eval** —
  Belyakova, Chung, Gelinas, Nash, Tate, Vitek (OOPSLA 2020). Insulating
  optimized code from redefinition by `eval`: #808 consequence 2, the open
  world. [10.1145/3428275](https://doi.org/10.1145/3428275)
- **What We Eval in the Shadows: A Large-Scale Study of eval in R Programs** —
  Goel, Donat-Bouillud, Křikava, Kirsch, Vitek (OOPSLA 2021). How `eval` is used in practice; evidence for #753's classes.
  [10.1145/3485502](https://doi.org/10.1145/3485502)
- **Hygienic Macro Technology** — Clinger, Wand (HOPL IV, 2020). [10.1145/3386330](https://doi.org/10.1145/3386330);
  **Evolution of Emacs Lisp** — Monnier, Sperber (HOPL IV, 2020). [10.1145/3386324](https://doi.org/10.1145/3386324)
- **Dependent Type Systems as Macros** — Chang, Ballantyne, Turner, Bowman
  (POPL 2020). Type rules written as macros (Turnstile+): the Racket answer to
  user-declared typing rules. [10.1145/3371071](https://doi.org/10.1145/3371071)
- **MacoCaml: Staging Composable and Compilable Macros** (ICFP 2023)
  [10.1145/3607851](https://doi.org/10.1145/3607851); **Staged Compilation with
  Two-Level Type Theory** (ICFP 2022) [10.1145/3547641](https://doi.org/10.1145/3547641);
  **When Do Staging Annotations Preserve Semantics?** (OOPSLA 2026)
  [10.1145/3839477](https://doi.org/10.1145/3839477). Staging as the typed
  route to #691/#692.
- **Partial Evaluation, Whole-Program Compilation** — Fallin, Bernstein
  (PLDI 2025). Deriving a compiler for a dynamic-language runtime by partial
  evaluation of its interpreter; relevant to #446.
  [10.1145/3729259](https://doi.org/10.1145/3729259)

### Effects, handlers and capabilities (#808 §3, #779, #777)

- **Effects as Capabilities: Effect Handlers and Lightweight Effect
  Polymorphism** (OOPSLA 2020) [10.1145/3428194](https://doi.org/10.1145/3428194);
  **From Capabilities to Regions: Enabling Efficient Compilation of Lexical
  Effect Handlers** (OOPSLA 2023) [10.1145/3622831](https://doi.org/10.1145/3622831);
  **Lexical Effect Handlers, Directly** (OOPSLA 2024)
  [10.1145/3689770](https://doi.org/10.1145/3689770); **Zero-Overhead Lexical
  Effect Handlers** (OOPSLA 2025) [10.1145/3763177](https://doi.org/10.1145/3763177).
  Lamedh's capabilities as effect labels.
- **Effect Handlers, Evidently** (ICFP 2020) [10.1145/3408981](https://doi.org/10.1145/3408981);
  **Generalized Evidence Passing for Effect Handlers** (ICFP 2021)
  [10.1145/3473576](https://doi.org/10.1145/3473576);
  **Tracing Just-in-Time Compilation for Effects and Handlers** (OOPSLA 2025)
  [10.1145/3763085](https://doi.org/10.1145/3763085). Compiling handlers; the
  typed-tier cost raised on #779.
- **Compiling Symbolic Execution with Staging and Algebraic Effects** — Wei,
  Bračevac, Tan, Rompf (OOPSLA 2020). #779's `$symbolic` built from handlers
  plus staging. [10.1145/3428232](https://doi.org/10.1145/3428232)
- **Programming Backpropagation with Reverse Handlers for Arrows** (ICFP 2026).
  [10.1145/3828704](https://doi.org/10.1145/3828704)
- **Gradual Typing for Effect Handlers** (OOPSLA 2023)
  [10.1145/3622860](https://doi.org/10.1145/3622860); **Fast and Efficient
  Boolean Unification for Hindley-Milner-Style Type and Effect Systems**
  (OOPSLA 2023) [10.1145/3622816](https://doi.org/10.1145/3622816);
  **Affect: An Affine Type and Effect System** (POPL 2025)
  [10.1145/3704841](https://doi.org/10.1145/3704841).
- **Type, Ability, and Effect Systems: Perspectives on Purity, Semantics, and
  Expressiveness** — Bao, Rompf (OOPSLA 2026). Monads vs effect systems vs
  capabilities. [10.1145/3839518](https://doi.org/10.1145/3839518)
- **Gradient: Gradual Compartmentalization via Object Capabilities Tracked in
  Types** (OOPSLA 2024) [10.1145/3689751](https://doi.org/10.1145/3689751);
  **Fighting Supply Chain Attacks with Effect Systems** (OOPSLA 2026)
  [10.1145/3839494](https://doi.org/10.1145/3839494). Intra-language
  authority, the axis #777 says is unguarded.

### Grades and linearity (#693, #777)

- **A Graded Dependent Type System with a Usage-Aware Semantics** (POPL 2021)
  [10.1145/3434331](https://doi.org/10.1145/3434331); **A Graded Modal
  Dependent Type Theory with a Universe and Erasure, Formalized** (ICFP 2023)
  [10.1145/3607862](https://doi.org/10.1145/3607862); **Same Coeffect,
  Different Base: Connecting Two Dominant Approaches to Graded Types**
  (ICFP 2026) [10.1145/3828697](https://doi.org/10.1145/3828697); **On
  Recursion in Graded Modal Type Theory** (ICFP 2026)
  [10.1145/3828677](https://doi.org/10.1145/3828677); **Linear Types with
  Dynamic Multiplicities in Dependent Type Theory** (ICFP 2025)
  [10.1145/3747531](https://doi.org/10.1145/3747531).
- **Linearly Qualified Types: Generic Inference for Capabilities and
  Uniqueness** (ICFP 2022) [10.1145/3547626](https://doi.org/10.1145/3547626).

### Inference for dynamic languages and rows (`46-hm-check`)

- **Polymorphic Type Inference for Dynamic Languages** (POPL 2024)
  [10.1145/3632882](https://doi.org/10.1145/3632882); **Type Inference for
  Functional and Imperative Dynamic Languages** (OOPSLA 2026)
  [10.1145/3798220](https://doi.org/10.1145/3798220); **Revisiting Row
  Polymorphism for Set-Theoretic Types** (OOPSLA 2026)
  [10.1145/3839505](https://doi.org/10.1145/3839505); **The Simple Essence of
  Algebraic Subtyping** (ICFP 2020) [10.1145/3409006](https://doi.org/10.1145/3409006);
  **Practical Type Inference with Levels** (PLDI 2025)
  [10.1145/3729338](https://doi.org/10.1145/3729338).

### Gradual typing and blame (#799)

- **How to Evaluate Blame for Gradual Types** (ICFP 2021)
  [10.1145/3473573](https://doi.org/10.1145/3473573) and **Part 2** (ICFP 2023)
  [10.1145/3607836](https://doi.org/10.1145/3607836); **Graduality and
  Parametricity: Together Again for the First Time** (POPL 2020)
  [10.1145/3371114](https://doi.org/10.1145/3371114); **Space-Efficient
  Polymorphic Gradual Typing, Mostly Parametric** (PLDI 2024)
  [10.1145/3656441](https://doi.org/10.1145/3656441).

### Logic programming (the Prolog line)

- **The Verse Calculus: A Core Calculus for Deterministic Functional Logic
  Programming** (ICFP 2023) [10.1145/3607845](https://doi.org/10.1145/3607845);
  **Finite-Choice Logic Programming** (POPL 2025)
  [10.1145/3704849](https://doi.org/10.1145/3704849); **Domain-Theoretic
  Semantics for Functional Logic Programming** (POPL 2026)
  [10.1145/3776699](https://doi.org/10.1145/3776699); **Flix: A Design for
  Language-Integrated Datalog** (OOPSLA 2025) [10.1145/3763126](https://doi.org/10.1145/3763126).

### Agents, synthesis and the REPL

- **Statically Contextualizing Large Language Models with Typed Holes** —
  Blinn, Li, Kim, Omar (OOPSLA 2024). [10.1145/3689728](https://doi.org/10.1145/3689728)
- **Programming with a Read-Eval-Synth Loop** — Peleg, Gabay, Itzhaky, Yahav
  (OOPSLA 2020). Synthesis inside the REPL. [10.1145/3428227](https://doi.org/10.1145/3428227)
- **Automated Program Refinement: Guide and Verify Code Large Language Model
  with Refinement Calculus** (POPL 2025) [10.1145/3704905](https://doi.org/10.1145/3704905);
  **SAIL: Sound Abstract Interpreters with LLMs** (PLDI 2026)
  [10.1145/3808308](https://doi.org/10.1145/3808308);
  **RunbookFX: Type- and Effect-Safe LLM Synthesis** (ICFP 2026)
  [10.1145/3828675](https://doi.org/10.1145/3828675).
