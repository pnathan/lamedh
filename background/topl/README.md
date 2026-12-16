# Background: ACM TOPLAS, 2020–2026

An index of every item in *ACM Transactions on Programming Languages and
Systems* (TOPLAS), volumes 42 (2020) through 48 (2026): title, authors, DOI,
volume, issue and abstract. It exists so we can choose papers to pull in
full from the ACM Digital Library. It is reading material, not part of the
language: nothing here is normative and nothing here is loaded or built.

| Volume | Year | File |
|---|---|---|
| 42 | 2020 | [toplas/2020.md](toplas/2020.md) |
| 43 | 2021 | [toplas/2021.md](toplas/2021.md) |
| 44 | 2022 | [toplas/2022.md](toplas/2022.md) |
| 45 | 2023 | [toplas/2023.md](toplas/2023.md) |
| 46 | 2024 | [toplas/2024.md](toplas/2024.md) |
| 47 | 2025 | [toplas/2025.md](toplas/2025.md) |
| 48 | 2026 | [toplas/2026.md](toplas/2026.md) |

Machine-readable records: [toplas.json](toplas.json).

## Scope and sources

- **Unit is the volume, not the calendar date.** Volume 42 issue 1 appeared
  online in November and December 2019; it is included. Online-first articles
  with no volume yet are filed under their issue year.
- **144 items; 137 have abstracts.** The seven without are editorials and
  special-section introductions.
- **Source:** the public Crossref REST API (journal ISSN 1558-4593). Abstracts
  Crossref lacks are filled from OpenAlex when it has them. The Crossref
  selection agrees with OpenAlex's TOPLAS listing (source `S41449414`) for
  2020–2026: no article in one is missing from the other, apart from the five
  volume 42 issue 1 items dated 2019. As of 2026-12-16.
- **Rights.** Titles and abstracts are bibliographic metadata as deposited by
  the publisher with Crossref; the abstracts remain © ACM and their authors and
  are reproduced here only to index the literature. Full texts are in the ACM
  Digital Library and are not reproduced.
- **Regenerate:** `python3 background/topl/fetch_toplas.py [FIRST_VOL [LAST_VOL]]`
  (standard library only; rewrites `toplas.json` and `toplas/*.md`).

Not covered: *PACMPL* (the POPL, ICFP, OOPSLA proceedings), which carries most
of the field's output and is several times larger. The same script can be
pointed at its ISSN (2475-1421) if we want it.

## Shortlist for Lamedh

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
