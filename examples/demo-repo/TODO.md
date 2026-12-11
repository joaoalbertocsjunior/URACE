# Demo Repo — Known Fixable Tasks

Tasks in this file are fixture inputs for URACE integration tests. Each task
has a file location, line reference, and clear acceptance criterion so the
executor has everything it needs to produce a verifiable diff.

## Task 1 — Add docstring to `format_output()`

**File:** `demo-lib/src/lib.rs`
**Function:** `format_output`
**Issue:** The function lacks a doc comment explaining its purpose and parameters.
**Acceptance:** Add a `///` doc comment immediately above `fn format_output` that
describes what the function does, its `input` parameter, and its return value.
The comment must be valid Rust doc syntax and pass `cargo doc --no-deps`.
