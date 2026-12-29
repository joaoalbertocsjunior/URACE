//! 21-D: HTTP health check server.
//!
//! Binds a TCP listener on `0.0.0.0:{port}` (default: 9090, overridable via
//! `URACE_HEALTH_PORT`). Serves three routes:
//!
//! - `GET /health` → 200 JSON `{"status":"ok"|"degraded"|"offline",...}`
//! - `GET /ready`  → 200 `{"ready":true}` or 503 `{"ready":false,"reason":"no peers"}`
//! - `GET /metrics`→ Prometheus text format (delegates to `gather_metrics()`)
//! - anything else → 404

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

/// Runtime state surfaced by the health endpoint.
pub struct HealthState {
    pub peers: usize,
    pub cycle: u64,
    pub p2p_active: bool,
    pub settlement_active: bool,
    pub solo_mode: bool,
}

impl HealthState {
    pub fn new() -> Self {
        HealthState {
            peers: 0,
            cycle: 0,
            p2p_active: false,
            settlement_active: false,
            solo_mode: false,
        }
    }
}

impl Default for HealthState {
    fn default() -> Self {
        Self::new()
    }
}

/// Determine health status string from state.
///
/// Extracted as a pure function so it can be unit-tested without network I/O.
pub fn health_status(state: &HealthState) -> &'static str {
    if state.peers >= 3 && state.p2p_active {
        "ok"
    } else if state.peers >= 1 || state.solo_mode {
        "degraded"
    } else {
        "offline"
    }
}

/// Route an HTTP request line to a response (status, body).
///
/// Extracted as a pure function so it can be unit-tested without network I/O.
/// Returns `(http_status_code, content_type, body)`.
pub fn route_request(
    request_line: &str,
    state: &HealthState,
    metrics_fn: impl Fn() -> Option<String>,
) -> (u16, &'static str, String) {
    let method_path: Vec<&str> = request_line.splitn(3, ' ').collect();
    if method_path.len() < 2 || method_path[0] != "GET" {
        return (
            404,
            "application/json",
            r#"{"error":"not found"}"#.to_string(),
        );
    }
    let path = method_path[1].splitn(2, '?').next().unwrap_or("");
    match path {
        "/health" => {
            let status = health_status(state);
            let body = format!(
                r#"{{"status":"{status}","peers":{peers},"cycle":{cycle},"p2p":{p2p},"settlement":{settlement}}}"#,
                peers = state.peers,
                cycle = state.cycle,
                p2p = state.p2p_active,
                settlement = state.settlement_active,
            );
            (200, "application/json", body)
        }
        "/ready" => {
            if state.peers >= 1 || state.solo_mode {
                (200, "application/json", r#"{"ready":true}"#.to_string())
            } else {
                (
                    503,
                    "application/json",
                    r#"{"ready":false,"reason":"no peers"}"#.to_string(),
                )
            }
        }
        "/metrics" => match metrics_fn() {
            Some(metrics_text) => (200, "text/plain; version=0.0.4", metrics_text),
            None => (
                501,
                "application/json",
                r#"{"error":"metrics not available"}"#.to_string(),
            ),
        },
        _ => (
            404,
            "application/json",
            r#"{"error":"not found"}"#.to_string(),
        ),
    }
}

fn http_response(status: u16, content_type: &str, body: &str) -> String {
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        _ => "Unknown",
    };
    format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// Start the health check HTTP server.
///
/// Reads `URACE_HEALTH_PORT` env var, falling back to `port`. Non-fatal if bind fails.
pub fn start_health_server(state: Arc<Mutex<HealthState>>, port: u16) {
    let effective_port = std::env::var("URACE_HEALTH_PORT")
        .ok()
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(port);

    let addr = format!("0.0.0.0:{effective_port}");
    let listener = match TcpListener::bind(&addr) {
        Ok(l) => {
            tracing::info!(addr, "health server listening");
            l
        }
        Err(e) => {
            tracing::warn!(addr, error = %e, "health server: bind failed — running without health endpoint");
            return;
        }
    };

    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let stream = match stream {
                Ok(s) => s,
                Err(_) => continue,
            };
            let state = state.clone();
            std::thread::spawn(move || {
                handle_connection(stream, state);
            });
        }
    });
}

fn handle_connection(mut stream: std::net::TcpStream, state: Arc<Mutex<HealthState>>) {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let reader = BufReader::new(&stream);
    let first_line = reader.lines().next();
    let request_line = match first_line {
        Some(Ok(line)) => line,
        _ => return,
    };

    let (status_code, content_type, body) = {
        let guard = match state.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        // Attempt to call gather_metrics; if the module isn't compiled yet, return None.
        let metrics_fn = || -> Option<String> {
            #[cfg(feature = "prometheus-metrics")]
            {
                Some(crate::metrics::gather_metrics())
            }
            #[cfg(not(feature = "prometheus-metrics"))]
            {
                // Try to call it dynamically — if it's available at link time, use it.
                // Otherwise return None to signal 501.
                None
            }
        };
        route_request(&request_line, &*guard, metrics_fn)
    };

    let response = http_response(status_code, content_type, &body);
    let _ = stream.write_all(response.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok_state() -> HealthState {
        HealthState {
            peers: 5,
            cycle: 10,
            p2p_active: true,
            settlement_active: true,
            solo_mode: false,
        }
    }

    fn degraded_state() -> HealthState {
        HealthState {
            peers: 1,
            cycle: 3,
            p2p_active: false,
            settlement_active: false,
            solo_mode: false,
        }
    }

    fn offline_state() -> HealthState {
        HealthState::new()
    }

    fn solo_state() -> HealthState {
        HealthState {
            peers: 0,
            cycle: 1,
            p2p_active: false,
            settlement_active: false,
            solo_mode: true,
        }
    }

    #[test]
    fn health_state_new_works() {
        let s = HealthState::new();
        assert_eq!(s.peers, 0);
        assert_eq!(s.cycle, 0);
        assert!(!s.p2p_active);
        assert!(!s.settlement_active);
        assert!(!s.solo_mode);
    }

    #[test]
    fn health_status_ok_when_3_peers_and_p2p_active() {
        assert_eq!(health_status(&ok_state()), "ok");
    }

    #[test]
    fn health_status_degraded_when_1_peer() {
        assert_eq!(health_status(&degraded_state()), "degraded");
    }

    #[test]
    fn health_status_offline_when_no_peers() {
        assert_eq!(health_status(&offline_state()), "offline");
    }

    #[test]
    fn health_status_degraded_in_solo_mode() {
        // solo_mode=true with 0 peers → degraded (not offline)
        assert_eq!(health_status(&solo_state()), "degraded");
    }

    #[test]
    fn route_health_200() {
        let (code, _, body) = route_request("GET /health HTTP/1.1", &ok_state(), || None);
        assert_eq!(code, 200);
        assert!(body.contains("ok"), "body: {body}");
        assert!(body.contains("\"peers\":5"), "body: {body}");
        assert!(body.contains("\"cycle\":10"), "body: {body}");
    }

    #[test]
    fn route_ready_200_when_peers_available() {
        let (code, _, body) = route_request("GET /ready HTTP/1.1", &ok_state(), || None);
        assert_eq!(code, 200);
        assert!(body.contains("true"), "body: {body}");
    }

    #[test]
    fn route_ready_503_when_no_peers_and_not_solo() {
        let (code, _, body) = route_request("GET /ready HTTP/1.1", &offline_state(), || None);
        assert_eq!(code, 503);
        assert!(body.contains("no peers"), "body: {body}");
    }

    #[test]
    fn route_ready_200_in_solo_mode() {
        let (code, _, body) = route_request("GET /ready HTTP/1.1", &solo_state(), || None);
        assert_eq!(code, 200);
        assert!(body.contains("true"), "body: {body}");
    }

    #[test]
    fn route_metrics_501_when_metrics_unavailable() {
        let (code, _, _) = route_request("GET /metrics HTTP/1.1", &ok_state(), || None);
        assert_eq!(code, 501);
    }

    #[test]
    fn route_metrics_200_when_metrics_available() {
        let metrics_text = "# HELP test_total\ntest_total 1\n".to_string();
        let (code, _, body) = route_request("GET /metrics HTTP/1.1", &ok_state(), || {
            Some(metrics_text.clone())
        });
        assert_eq!(code, 200);
        assert_eq!(body, metrics_text);
    }

    #[test]
    fn route_404_for_unknown_path() {
        let (code, _, _) = route_request("GET /unknown HTTP/1.1", &ok_state(), || None);
        assert_eq!(code, 404);
    }

    #[test]
    fn route_404_for_non_get() {
        let (code, _, _) = route_request("POST /health HTTP/1.1", &ok_state(), || None);
        assert_eq!(code, 404);
    }
}
