# Sprint 224 — Wire AcceptedStateResolver into all execution paths

**Date:** 2026-12-13  **Closes:** G170  **Status:** Done

`AcceptedStateResolver::accept_candidate()` now called on ALL paths in `work_dispatch.rs` after ReconciliationVerdict::Accept — P2P path (`work_dispatch.rs:283–284`) and OpenHands path (`work_dispatch.rs:287–289`) previously skipped acceptance; `accepted_state.accept_candidate()` returns `AcceptedContributionId` used by downstream settlement; test `accepted_state_wired` asserts P2P path updates `AcceptedProductState` and credits UCR only after acceptance.
