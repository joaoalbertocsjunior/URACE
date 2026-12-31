# urace-spec-dsl

## Role
Parser for the URACE spec DSL. Expresses requirements the executor must satisfy: `require`/`forbid`/`assert` predicates, `benchmark`, `coverage`, and worked `example` blocks.

## Grammar
```
spec    := "spec" IDENT "{" clause* "}"
clause  := "require" pred | "forbid" pred | "assert" pred
         | "benchmark" STR "max_regression_pct" NUMBER
         | "coverage" STR "min_pct" NUMBER
         | "example" "{" "input" ":" STR "expected" ":" STR "}"
pred    := "test" STR "passes"
         | "fn" PATH "::" IDENT "(" ARGS ")" "->" RETURN
         | "file" STR "contains" REGEX
         | "not" pred
         | "(" pred "and" pred ")"
         | "(" pred "or" pred ")"
# comments run through end-of-line
```

## Entry points
- src/lib.rs — nom-based parser, `Spec`, `Clause`, `Pred` ASTs

## Local commands
cd core && cargo build -p urace-spec-dsl -j1
cd core && cargo test --lib -p urace-spec-dsl -j1

## Owned invariants
- Grammar above is the normative spec; any production added here requires a corresponding downstream consumer in `urace-executor`.
- Parser is total on well-formed input; ill-formed input returns `Result::Err` with a located error, never panics.
- `forbid` and `require` are duals: `forbid p` ≡ `require (not p)`; downstream must treat them symmetrically.

## Pitfalls
- nom combinators swallow whitespace; keep comment stripping before token parse, not interleaved.
- Do not extend the grammar informally — every production needs a corresponding executor check or the clause becomes a silent no-op.
- `example` blocks are evaluated by the executor, not the parser; parse step only validates shape.
