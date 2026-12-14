//! OpenHands stub integration test.
//!
//! Spins a minimal axum HTTP server that implements the OpenHands API subset:
//!   POST /api/conversations        → returns { conversation_id }
//!   POST /api/conversations/{id}/events → 200 OK
//!   GET  /api/conversations/{id}   → returns { state: "finished", last_message }
//!   GET  /health                   → 200 OK
//!
//! Verifies that OpenHandsAdapter.submit() returns a completed ExecutionStatus
//! with output from the stub server.

#[cfg(feature = "openhands")]
mod tests {
    use axum::{
        extract::Path,
        http::StatusCode,
        response::Json,
        routing::{get, post},
        Router,
    };
    use serde_json::json;
    use std::net::SocketAddr;
    use urace_executor::{ExecutorAdapter, OpenHandsAdapter, OpenHandsConfig};
    use urace_types::{BoundedWorkRequestBuilder, ExecutionStatus};
    use secrecy::SecretString;
    use rust_decimal::Decimal;

    /// Spin a stub OpenHands server on a random port; return the bound URL.
    async fn start_stub_server() -> String {
        let app = Router::new()
            .route("/health", get(|| async { StatusCode::OK }))
            .route(
                "/api/conversations",
                post(|| async {
                    Json(json!({ "conversation_id": "stub-conv-001" }))
                }),
            )
            .route(
                "/api/conversations/:id/events",
                post(|Path(_id): Path<String>| async { StatusCode::OK }),
            )
            .route(
                "/api/conversations/:id",
                get(|Path(_id): Path<String>| async {
                    Json(json!({
                        "state": "finished",
                        "last_message": "stub: task completed successfully",
                        "metrics": {
                            "model_stats": {
                                "total_tokens": 42,
                                "total_cost": 0.0001
                            }
                        }
                    }))
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr: SocketAddr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        // Give the server a moment to start.
        tokio::time::sleep(tokio::time::Duration::from_millis(20)).await;
        format!("http://127.0.0.1:{}", addr.port())
    }

    /// OpenHandsAdapter submit → Completed status via stub server.
    #[tokio::test]
    async fn openhands_stub_submit_returns_completed() {
        let base_url = start_stub_server().await;

        // All OpenHandsAdapter work must run in a blocking context (uses reqwest::blocking).
        let status = tokio::task::spawn_blocking(move || {
            let config = OpenHandsConfig {
                base_url: base_url.clone(),
                api_key: None,
                poll_interval_ms: 50,
                max_polls: 5,
                request_timeout_secs: 120,
            };
            let adapter = OpenHandsAdapter::new(config);

            let request = BoundedWorkRequestBuilder::new(
                "test-intent",
                SecretString::from("test-token".to_string()),
                Decimal::new(1, 2), // $0.01
                30,
                "baseline-state-001",
                "Write a hello world function",
            )
            .build()
            .expect("request build");

            let handle = adapter.submit(request).expect("submit should succeed");
            adapter.status(&handle).expect("status check")
        })
        .await
        .expect("spawn_blocking");

        assert_eq!(
            status,
            ExecutionStatus::Completed,
            "expected Completed, got {status:?}"
        );
    }
}
