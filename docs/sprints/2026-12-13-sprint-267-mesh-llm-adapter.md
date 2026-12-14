# Sprint 267 — Mesh-LLM inference adapter (optional)

**Date:** 2026-12-13  **Closes:** G216  **Status:** Done

`urace-adapters/src/mesh_llm.rs` — `MeshLlmAdapter` implementing `InferenceAdapter`; calls `POST {base_url}/v1/chat/completions` with OpenAI-compatible body; `base_url` from `config.inference.mesh_llm_endpoint`; bearer auth from `MESH_LLM_API_KEY` env var; `InferenceBackend { Native | MeshLlm { endpoint } }` added to `RuntimeConfig.inference`; disabled by default; test `mesh_llm_adapter` mocks HTTP server and verifies correct endpoint and structured response.
