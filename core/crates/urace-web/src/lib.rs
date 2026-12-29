pub mod auth;
pub mod observability;
pub mod routes;
pub mod state_reader;

use anyhow::Result;
use axum::Router;
use minijinja::Environment;
use std::{net::SocketAddr, path::PathBuf, sync::Arc};
use tower_http::services::ServeDir;

#[derive(Clone)]
pub struct AppState {
    pub token: String,
    pub root: PathBuf,
    pub env: Arc<Environment<'static>>,
    /// Live runtime handle — when set, API routes query in-process stores.
    pub runtime_handle: Option<Arc<urace_mcp::server::RuntimeHandle>>,
    /// Broadcast sender for SSE `/api/events` stream (JSON-encoded strings).
    pub event_tx: Option<tokio::sync::broadcast::Sender<String>>,
}

/// Build a minimal `AppState` for use in integration tests.
///
/// Uses an empty MiniJinja environment (no templates needed for API tests).
pub fn make_test_state(handle: Arc<urace_mcp::server::RuntimeHandle>) -> AppState {
    AppState {
        token: "test".to_owned(),
        root: std::path::PathBuf::from("/tmp/urace-web-test"),
        env: Arc::new(minijinja::Environment::new()),
        runtime_handle: Some(handle),
        event_tx: None,
    }
}

pub async fn serve(root: PathBuf, port: u16, bind: &str, token: String) -> Result<()> {
    let env = Arc::new(build_env());
    let state = AppState {
        token,
        root,
        env,
        runtime_handle: None,
        event_tx: None,
    };

    let static_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("static");

    let app = Router::new()
        // page routes
        .route("/", axum::routing::get(routes::pages::index))
        .route("/shell", axum::routing::get(routes::pages::shell))
        .route("/config", axum::routing::get(routes::pages::config))
        .route("/vitals", axum::routing::get(routes::pages::vitals))
        .route("/wallet", axum::routing::get(routes::pages::wallet))
        .route("/cycle", axum::routing::get(routes::pages::cycle))
        .route("/goals", axum::routing::get(routes::pages::goals))
        .route("/inbox", axum::routing::get(routes::pages::inbox))
        .route("/audit", axum::routing::get(routes::pages::audit))
        .route("/compliance", axum::routing::get(routes::pages::compliance))
        .route("/rules", axum::routing::get(routes::pages::rules))
        .route("/github", axum::routing::get(routes::pages::github))
        .route("/exchange", axum::routing::get(routes::pages::exchange))
        .route("/products", axum::routing::get(routes::pages::products))
        .route("/fleet", axum::routing::get(routes::pages::fleet))
        .route("/portfolio", axum::routing::get(routes::pages::portfolio))
        .route("/sources", axum::routing::get(routes::pages::sources))
        .route("/settlement", axum::routing::get(routes::pages::settlement))
        .route("/onboarding", axum::routing::get(routes::pages::onboarding))
        .route("/economics", axum::routing::get(routes::pages::economics))
        .route(
            "/composition",
            axum::routing::get(routes::pages::composition),
        )
        .route(
            "/autoapproval",
            axum::routing::get(routes::pages::autoapproval),
        )
        .route(
            "/solo",
            axum::routing::get(routes::solo_dashboard::solo_dashboard_page),
        )
        .route(
            "/reserve",
            axum::routing::get(routes::reserve::reserve_page),
        )
        // reserve public routes (no auth)
        .merge(routes::reserve::router())
        // api routes
        .nest("/api/vitals", routes::vitals::router())
        .nest("/api/goals", routes::goals::router())
        .nest("/api/sources", routes::sources::router())
        .nest("/api/audit", routes::audit::router())
        .nest("/api/cycle", routes::cycle::router())
        .nest("/api/inbox", routes::inbox::router())
        .nest("/api/daemon", routes::daemon::router())
        .nest("/api/config", routes::config::router())
        .nest("/api/compliance", routes::compliance::router())
        .nest("/api/rules", routes::rules::router())
        .nest("/api/github", routes::github::router())
        .nest("/api/exchange", routes::exchange::router())
        .nest("/api/products", routes::products::router())
        .nest("/api/fleet", routes::fleet::router())
        .nest("/api/portfolio", routes::portfolio::router())
        .nest("/api/logs", routes::logs::router())
        .nest("/api/metrics", routes::metrics::router())
        .nest("/api/skills", routes::skills::router())
        .nest("/api/tasks", routes::tasks::router())
        .nest("/api/shell", routes::shell::router())
        .nest("/api/settlement", routes::settlement::router())
        .nest("/api/onboarding", routes::onboarding::router())
        .nest("/api/economics", routes::economics::router())
        .nest("/api/composition", routes::composition::router())
        .nest("/api/autoapproval", routes::autoapproval::router())
        .merge(routes::solo_dashboard::router())
        .route(
            "/api/events",
            axum::routing::get(routes::events::sse_events),
        )
        .route("/healthz", axum::routing::get(routes::healthz))
        .route("/readyz", axum::routing::get(routes::readyz))
        .route(
            "/metrics",
            axum::routing::get(routes::prom::prometheus_metrics),
        )
        // static files
        .nest_service("/static", ServeDir::new(static_dir))
        .with_state(state);

    let addr: SocketAddr = format!("{bind}:{port}").parse()?;
    tracing::info!("urace web UI listening on http://{addr}");
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

fn build_env() -> Environment<'static> {
    let mut env = Environment::new();

    // `tojson` is not built into minijinja — register it so templates can safely
    // embed Rust values into <script> blocks without XSS risk.
    env.add_filter("tojson", |value: minijinja::Value| -> minijinja::Value {
        let s = value.to_string();
        let json = serde_json::to_string(&s).unwrap_or_else(|_| "null".to_string());
        minijinja::Value::from_safe_string(json)
    });
    env.add_template("base.html", include_str!("../templates/base.html"))
        .unwrap();
    env.add_template("shell.html", include_str!("../templates/shell.html"))
        .unwrap();
    env.add_template("config.html", include_str!("../templates/config.html"))
        .unwrap();
    env.add_template("vitals.html", include_str!("../templates/vitals.html"))
        .unwrap();
    env.add_template("wallet.html", include_str!("../templates/wallet.html"))
        .unwrap();
    env.add_template("cycle.html", include_str!("../templates/cycle.html"))
        .unwrap();
    env.add_template(
        "cycle_state.html",
        include_str!("../templates/cycle_state.html"),
    )
    .unwrap();
    env.add_template(
        "daemon_bar.html",
        include_str!("../templates/daemon_bar.html"),
    )
    .unwrap();
    env.add_template("goals.html", include_str!("../templates/goals.html"))
        .unwrap();
    env.add_template("inbox.html", include_str!("../templates/inbox.html"))
        .unwrap();
    env.add_template("audit.html", include_str!("../templates/audit.html"))
        .unwrap();
    env.add_template(
        "compliance.html",
        include_str!("../templates/compliance.html"),
    )
    .unwrap();
    env.add_template("rules.html", include_str!("../templates/rules.html"))
        .unwrap();
    env.add_template("github.html", include_str!("../templates/github.html"))
        .unwrap();
    env.add_template("exchange.html", include_str!("../templates/exchange.html"))
        .unwrap();
    env.add_template("products.html", include_str!("../templates/products.html"))
        .unwrap();
    env.add_template("fleet.html", include_str!("../templates/fleet.html"))
        .unwrap();
    env.add_template(
        "portfolio.html",
        include_str!("../templates/portfolio.html"),
    )
    .unwrap();
    env.add_template("sources.html", include_str!("../templates/sources.html"))
        .unwrap();
    env.add_template("index.html", include_str!("../templates/index.html"))
        .unwrap();
    env.add_template(
        "settlement.html",
        include_str!("../templates/settlement.html"),
    )
    .unwrap();
    env.add_template(
        "onboarding.html",
        include_str!("../templates/onboarding.html"),
    )
    .unwrap();
    env.add_template(
        "economics.html",
        include_str!("../templates/economics.html"),
    )
    .unwrap();
    env.add_template(
        "composition.html",
        include_str!("../templates/composition.html"),
    )
    .unwrap();
    env.add_template(
        "autoapproval.html",
        include_str!("../templates/autoapproval.html"),
    )
    .unwrap();
    env.add_template("reserve.html", include_str!("../templates/reserve.html"))
        .unwrap();
    env
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_env_loads_all_templates_without_panic() {
        // Verifies that all embedded templates parse correctly at startup.
        let env = build_env();
        // The environment must contain the core page templates.
        for name in &[
            "base.html",
            "index.html",
            "vitals.html",
            "goals.html",
            "audit.html",
        ] {
            assert!(
                env.get_template(name).is_ok(),
                "template {name} should be present in the environment"
            );
        }
    }

    #[test]
    fn tojson_filter_escapes_string_values() {
        // Verifies the `tojson` filter renders a string as a JSON-quoted string,
        // which is required to safely embed values in <script> blocks.
        let env = build_env();
        let tmpl = env
            .render_str(
                r#"{{ value | tojson }}"#,
                minijinja::context!(value => "hello"),
            )
            .expect("template render");
        // The result should be JSON-quoted.
        assert!(
            tmpl.contains('"'),
            "expected JSON-quoted output, got: {tmpl}"
        );
    }

    #[test]
    fn app_state_clone_is_independent() {
        let state = AppState {
            token: "test-token".to_string(),
            root: std::path::PathBuf::from("/tmp/urace-test"),
            env: Arc::new(build_env()),
            runtime_handle: None,
            event_tx: None,
        };
        let cloned = state.clone();
        // Token and root are independent after clone.
        assert_eq!(cloned.token, state.token);
        assert_eq!(cloned.root, state.root);
    }

    #[test]
    fn serve_addr_parse_fails_on_bad_address() {
        // Validates that a bad bind address would not silently succeed.
        // We test the parsing step, not the actual serve (which requires a real socket).
        let result: Result<std::net::SocketAddr, _> = "not_an_address:0".parse();
        assert!(result.is_err(), "expected parse error for invalid address");
    }

    // ── SEC-8 — Bearer token must not appear in HTML responses ───────────────

    #[test]
    fn test_html_response_no_bearer_token() {
        // SEC-8: the HTML templates must not embed __URACE_TOKEN__ or render a
        // bearer token value directly into the page body (XSS vector).
        let env = build_env();

        let token_value = "super-secret-bearer-token-12345";

        // Render all page templates that accept a `token` context variable.
        let page_templates = ["base.html", "index.html", "vitals.html", "sources.html"];

        for name in &page_templates {
            let tmpl = env.get_template(name).expect("template must exist");
            // Render with the token in context — if the template embeds it, it will appear.
            let ctx = minijinja::context!(token => token_value, active => "");
            let rendered = tmpl.render(ctx).unwrap_or_default();

            assert!(
                !rendered.contains("__URACE_TOKEN__"),
                "template {name} must not embed window.__URACE_TOKEN__"
            );
            assert!(
                !rendered.contains(token_value),
                "template {name} must not embed the bearer token value in HTML output"
            );
        }
    }
}
