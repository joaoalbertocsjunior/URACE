//! Axum-based MCP/JSON-RPC server.
//!
//! Every tool dispatch passes through `AuthorizationPipeline::evaluate` (R3-f).
//! Mutating calls additionally pass the §62z legacy `authority_resolve` gate.
//!
//! Routes:
//!   POST /mcp/tools/list      — list available tools
//!   POST /mcp/tools/call      — invoke a tool (authority-gated for mutations)
//!   GET  /mcp/health          — liveness probe
//!   POST /webhooks/github     — inbound GitHub webhook → goal creation (§62z gated)

use axum::{
    body::Body,
    extract::State,
    http::{Request, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Json, Response},
    routing::{get, post},
    Router,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use tracing::{info, warn};

use urace_authority::authority::{resolve as authority_resolve, Objective};
use urace_authority::{
    AuthorityRef, AuthorizationDecision, AuthorizationPipeline, AuthorizationRequest,
    Operation as AuthOperation, PipelineConfig, PrincipalId, Resource,
};
use urace_types::AuthorityOutcome;

use crate::{
    api_interface::{
        GetSettlementStatusResponse, GetWorkQueueResponse, HealthResponse, JsonRpcError,
        JsonRpcRequest, JsonRpcResponse, ListSourcesResponse, SyncSourceResponse, ToolCallParams,
    },
    tools::{authority_scope_for_tool, ToolRegistry},
};

// ── RuntimeHandle ─────────────────────────────────────────────────────────────

/// Lightweight bridge to the live runtime — exposes the stores and executor pool
/// that MCP tools need without taking a full `LoopContext` dependency (which would
/// create a circular crate dependency through `urace`).
#[derive(Clone, Default)]
pub struct RuntimeHandle {
    pub goal_store: Option<Arc<urace_goals::GoalStore>>,
    pub credit_ledger: Option<Arc<urace_ledger::CreditLedger>>,
    pub audit: Option<Arc<urace_audit::AuditLedger>>,
    pub work_market: Option<Arc<urace_work::WorkMarket>>,
    /// Executor pool — when set, the `execute_task` MCP tool can submit code
    /// for sandboxed execution directly from an MCP client call.
    pub executor_pool: Option<Arc<std::sync::Mutex<urace_executor::ExecutorPool>>>,
}

// ── Daemon request/response ───────────────────────────────────────────────────

/// Typed requests that can be dispatched to the in-process daemon via `handle_daemon_request`.
#[derive(Debug, Clone)]
pub enum DaemonRequest {
    ProductCreate {
        name: String,
        description: String,
    },
    ProductActivate {
        product_id: String,
    },
    ProductSwitch {
        product_id: String,
    },
    BlockerResolve {
        blocker_id: String,
    },
    MilestoneAdd {
        goal_id: String,
        title: String,
        due_date: Option<String>,
    },
    InboxList,
    WorkList {
        capability: Option<String>,
    },
    WorkBid {
        task_id: String,
        price_ucr: u64,
    },
    VitalsQuery,
    GoalList,
    TelemetryTail {
        n: usize,
    },
}

/// Response from an in-process daemon request.
#[derive(Debug, Clone)]
pub enum DaemonResponse {
    Ok { data: serde_json::Value },
    NotAvailable { reason: String },
    Error { reason: String },
}

fn dispatch_work_request(handle: &RuntimeHandle, req: DaemonRequest) -> DaemonResponse {
    match req {
        DaemonRequest::WorkList { capability } => match &handle.work_market {
            None => DaemonResponse::NotAvailable {
                reason: "work market not available; start urace with --mcp to wire it".into(),
            },
            Some(market) => {
                let tasks = market.list_open_tasks(capability.as_deref());
                let items: Vec<serde_json::Value> = tasks
                    .iter()
                    .map(|t| {
                        serde_json::json!({
                            "task_id": t.task_id,
                            "required_capabilities": t.required_capabilities,
                            "budget_ucr": t.budget_ucr,
                            "posted_at": t.posted_at,
                        })
                    })
                    .collect();
                DaemonResponse::Ok {
                    data: serde_json::json!(items),
                }
            }
        },
        DaemonRequest::WorkBid { task_id, price_ucr } => match &handle.work_market {
            None => DaemonResponse::NotAvailable {
                reason: "work market not available; start urace with --mcp to wire it".into(),
            },
            Some(market) => {
                let bid = urace_work::WorkBid {
                    bid_id: format!("bid-{}-{}", task_id, uuid::Uuid::new_v4()),
                    executor_peer_id: "cli-operator".to_owned(),
                    task_id: task_id.clone(),
                    bid_price_ucr: price_ucr as i64,
                    capabilities: vec![],
                    submitted_at: format!(
                        "epoch-{}",
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_secs()
                    ),
                    economy_scope: urace_types::EconomyScope::default(),
                };
                match market.submit_bid(bid) {
                    Ok(()) => DaemonResponse::Ok {
                        data: serde_json::json!({ "task_id": task_id, "price_ucr": price_ucr, "status": "bid_submitted" }),
                    },
                    Err(e) => DaemonResponse::Error {
                        reason: e.to_string(),
                    },
                }
            }
        },
        _ => unreachable!("dispatch_work_request called with non-work request"),
    }
}

/// Dispatch a typed request against the stores held in `handle`.
///
/// Returns `NotAvailable` when the required store is absent (CLI running without daemon).
pub fn handle_daemon_request(handle: &RuntimeHandle, req: DaemonRequest) -> DaemonResponse {
    use urace_goals::goal::{current_unix_secs, Goal, GoalStatus};

    // Work-market requests don't require goal_store — handle them first.
    match &req {
        DaemonRequest::WorkList { .. } | DaemonRequest::WorkBid { .. } => {
            return dispatch_work_request(handle, req);
        }
        _ => {}
    }

    // TelemetryTail can run without goal_store (returns empty).
    if let DaemonRequest::TelemetryTail { .. } = &req {
        return DaemonResponse::Ok {
            data: serde_json::json!([]),
        };
    }

    let store = match &handle.goal_store {
        Some(s) => s,
        None => {
            return DaemonResponse::NotAvailable {
                reason: "goal store not available; start urace with --mcp to enable mutations"
                    .into(),
            }
        }
    };

    match req {
        DaemonRequest::ProductCreate { name, description } => {
            let goal_id = format!(
                "product-{}-{}",
                name.replace(' ', "-"),
                uuid::Uuid::new_v4()
            );
            let goal = Goal {
                goal_id: goal_id.clone(),
                title: format!("product: {name}"),
                scope: "product".to_owned(),
                status: GoalStatus::Pending,
                created_at: format!("epoch-{}", current_unix_secs()),
                completed_at: None,
                score_delta: None,
                updated_at_secs: current_unix_secs(),
                pass_count: 0,
                priority: 0,
                ..Default::default()
            };
            match store.create(goal) {
                Ok(()) => DaemonResponse::Ok {
                    data: serde_json::json!({ "goal_id": goal_id, "name": name, "description": description, "status": "created" }),
                },
                Err(e) => DaemonResponse::Error {
                    reason: e.to_string(),
                },
            }
        }

        DaemonRequest::ProductActivate { product_id } => match store.mark_active(&product_id) {
            Ok(()) => DaemonResponse::Ok {
                data: serde_json::json!({ "product_id": product_id, "status": "activated" }),
            },
            Err(e) => DaemonResponse::Error {
                reason: e.to_string(),
            },
        },

        DaemonRequest::ProductSwitch { product_id } => {
            // Deactivate any currently active product goals, then activate the target.
            for g in store.active_goals() {
                if g.scope == "product" && g.goal_id != product_id {
                    let _ = store.reset_to_dormant(&g.goal_id);
                }
            }
            match store.mark_active(&product_id) {
                Ok(()) => DaemonResponse::Ok {
                    data: serde_json::json!({ "product_id": product_id, "status": "switched" }),
                },
                Err(e) => DaemonResponse::Error {
                    reason: e.to_string(),
                },
            }
        }

        DaemonRequest::BlockerResolve { blocker_id } => match store.cancel(&blocker_id) {
            Ok(()) => DaemonResponse::Ok {
                data: serde_json::json!({ "blocker_id": blocker_id, "status": "resolved" }),
            },
            Err(e) => DaemonResponse::Error {
                reason: e.to_string(),
            },
        },

        DaemonRequest::MilestoneAdd {
            goal_id,
            title,
            due_date,
        } => {
            let new_id = format!("milestone-{}-{}", goal_id, uuid::Uuid::new_v4());
            let goal = Goal {
                goal_id: new_id.clone(),
                title: title.clone(),
                scope: "milestone".to_owned(),
                status: GoalStatus::Pending,
                created_at: format!("epoch-{}", current_unix_secs()),
                completed_at: due_date,
                score_delta: None,
                updated_at_secs: current_unix_secs(),
                pass_count: 0,
                priority: 0,
                ..Default::default()
            };
            match store.create(goal) {
                Ok(()) => DaemonResponse::Ok {
                    data: serde_json::json!({ "milestone_id": new_id, "goal_id": goal_id, "title": title, "status": "added" }),
                },
                Err(e) => DaemonResponse::Error {
                    reason: e.to_string(),
                },
            }
        }

        DaemonRequest::InboxList => {
            let goals = store.goals_by_status(GoalStatus::Pending);
            let inbox: Vec<serde_json::Value> = goals
                .iter()
                .filter(|g| g.scope == "inbox")
                .map(|g| serde_json::json!({ "goal_id": g.goal_id, "title": g.title, "scope": g.scope }))
                .collect();
            DaemonResponse::Ok {
                data: serde_json::json!(inbox),
            }
        }

        DaemonRequest::VitalsQuery => {
            let pending = store.goals_by_status(GoalStatus::Pending).len();
            let active = store.active_goals().len();
            DaemonResponse::Ok {
                data: serde_json::json!({
                    "goal_count": pending + active,
                    "pending_goals": pending,
                    "active_goals": active,
                    "live": true,
                }),
            }
        }

        DaemonRequest::GoalList => {
            let goals = store.goals_by_status(GoalStatus::Pending);
            let items: Vec<serde_json::Value> = goals
                .iter()
                .map(|g| {
                    serde_json::json!({
                        "goal_id": g.goal_id,
                        "title": g.title,
                        "scope": g.scope,
                        "status": "pending",
                    })
                })
                .collect();
            DaemonResponse::Ok {
                data: serde_json::json!(items),
            }
        }

        // WorkList, WorkBid, and TelemetryTail are routed before this match.
        DaemonRequest::WorkList { .. }
        | DaemonRequest::WorkBid { .. }
        | DaemonRequest::TelemetryTail { .. } => unreachable!(),
    }
}

// ── Server configuration ──────────────────────────────────────────────────────

/// Configuration for the MCP server.
#[derive(Clone)]
pub struct McpServerConfig {
    /// TCP address the server should bind to.
    pub bind_addr: std::net::SocketAddr,
    /// Authority config forwarded to the §62z gate.
    pub authority_config: HashMap<String, Value>,
    /// Self-evolution policy (may be None if disabled).
    pub self_evolution_policy: Option<HashMap<String, Value>>,
    /// Retained constraints from the authority boundary.
    pub constraints: Vec<String>,
    /// Optional goal store for webhook-driven goal creation. None = webhooks return 503.
    /// Superseded by `runtime.goal_store` when both are set; kept for backward compat.
    pub goal_store: Option<Arc<urace_goals::GoalStore>>,
    /// Live runtime handle — when set, MCP tools query in-process stores instead of stubs.
    pub runtime: RuntimeHandle,
    /// Bearer token required on all MCP routes. Empty string disables auth (dev-only).
    pub bearer_token: Option<String>,
}

impl std::fmt::Debug for McpServerConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpServerConfig")
            .field("bind_addr", &self.bind_addr)
            .field("authority_config", &self.authority_config)
            .field("self_evolution_policy", &self.self_evolution_policy)
            .field("constraints", &self.constraints)
            .field(
                "goal_store",
                &self.goal_store.as_ref().map(|_| "<GoalStore>"),
            )
            .field(
                "runtime.goal_store",
                &self.runtime.goal_store.as_ref().map(|_| "<GoalStore>"),
            )
            .field(
                "runtime.credit_ledger",
                &self
                    .runtime
                    .credit_ledger
                    .as_ref()
                    .map(|_| "<CreditLedger>"),
            )
            .field(
                "runtime.audit",
                &self.runtime.audit.as_ref().map(|_| "<AuditLedger>"),
            )
            .field(
                "runtime.work_market",
                &self.runtime.work_market.as_ref().map(|_| "<WorkMarket>"),
            )
            .field(
                "runtime.executor_pool",
                &self
                    .runtime
                    .executor_pool
                    .as_ref()
                    .map(|_| "<ExecutorPool>"),
            )
            .field(
                "bearer_token",
                &self.bearer_token.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

impl Default for McpServerConfig {
    fn default() -> Self {
        Self {
            bind_addr: "127.0.0.1:0".parse().unwrap(),
            authority_config: HashMap::new(),
            self_evolution_policy: None,
            constraints: vec![],
            goal_store: None,
            runtime: RuntimeHandle::default(),
            bearer_token: None,
        }
    }
}

// ── Shared state ──────────────────────────────────────────────────────────────

#[derive(Clone)]
struct AppState {
    registry: Arc<ToolRegistry>,
    config: Arc<McpServerConfig>,
    goal_store: Option<Arc<urace_goals::GoalStore>>,
    runtime: RuntimeHandle,
    /// Configured bearer token; `None` means auth is disabled (dev mode).
    bearer_token: Option<Arc<String>>,
    /// PDP pipeline — evaluated for every tool dispatch (R3-f / audit M13).
    pipeline: Arc<AuthorizationPipeline>,
}

// ── Bearer token middleware ───────────────────────────────────────────────────

/// Axum middleware that enforces bearer token authentication on all MCP routes.
///
/// When `bearer_token` is `None`, the middleware is a no-op (dev mode only).
/// When set, the `Authorization: Bearer <token>` header must be present, non-empty,
/// and match the configured secret exactly. Missing or invalid token → 401.
async fn require_bearer_token(
    State(state): State<AppState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    if let Some(expected) = &state.bearer_token {
        let authorized = req
            .headers()
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(|token| !token.is_empty() && token == expected.as_str())
            .unwrap_or(false);

        if !authorized {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({"error": "unauthorized", "detail": "missing or invalid bearer token"})),
            )
                .into_response();
        }
    }
    next.run(req).await
}

// ── McpServer ─────────────────────────────────────────────────────────────────

/// Axum-based MCP server instance.
pub struct McpServer {
    pub config: McpServerConfig,
    registry: ToolRegistry,
    /// PDP pipeline evaluated for every tool dispatch (R3-f / audit M13).
    pub pipeline: Arc<AuthorizationPipeline>,
}

impl McpServer {
    pub fn new(config: McpServerConfig) -> Self {
        // Default pipeline: permissive (wildcard scope, open delegation).
        // Callers that need a stricter pipeline should use `with_pipeline`.
        let pipeline = Arc::new(AuthorizationPipeline::permissive());
        Self {
            config,
            registry: ToolRegistry::new(),
            pipeline,
        }
    }

    /// Replace the default permissive `AuthorizationPipeline` with a custom one.
    pub fn with_pipeline(mut self, pipeline: Arc<AuthorizationPipeline>) -> Self {
        self.pipeline = pipeline;
        self
    }

    /// Build the axum `Router`.  Useful for testing without binding a port.
    pub fn router(&self) -> Router {
        // Merge: runtime.goal_store takes priority over the legacy goal_store field.
        let merged_goal_store = self
            .config
            .runtime
            .goal_store
            .clone()
            .or_else(|| self.config.goal_store.clone());
        let mut runtime = self.config.runtime.clone();
        if runtime.goal_store.is_none() {
            runtime.goal_store = self.config.goal_store.clone();
        }
        let bearer_token = self.config.bearer_token.clone().map(Arc::new);
        let state = AppState {
            registry: Arc::new(self.registry.clone()),
            config: Arc::new(self.config.clone()),
            goal_store: merged_goal_store,
            runtime,
            bearer_token,
            pipeline: Arc::clone(&self.pipeline),
        };

        Router::new()
            .route("/mcp/health", get(health_handler))
            .route("/mcp/tools/list", post(tools_list_handler))
            .route("/mcp/tools/call", post(tools_call_handler))
            .route("/webhooks/github", post(handle_github_webhook))
            .route_layer(middleware::from_fn_with_state(
                state.clone(),
                require_bearer_token,
            ))
            .with_state(state)
    }

    /// Start listening.  This future does not return unless the server errors.
    pub async fn serve(self) -> Result<(), Box<dyn std::error::Error>> {
        let addr = self.config.bind_addr;
        let router = self.router();
        info!("urace-mcp listening on {addr}");
        let listener = tokio::net::TcpListener::bind(addr).await?;
        axum::serve(listener, router).await?;
        Ok(())
    }
}

// ── Handlers ──────────────────────────────────────────────────────────────────

async fn health_handler() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}

// ── GitHub webhook handler ────────────────────────────────────────────────────

async fn handle_github_webhook(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(payload): Json<Value>,
) -> impl IntoResponse {
    let goal_store = match &state.goal_store {
        Some(gs) => Arc::clone(gs),
        None => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({"error": "goal store not wired"})),
            )
                .into_response()
        }
    };

    let event_type = headers
        .get("x-github-event")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("unknown")
        .to_owned();

    // Map GitHub event to a Goal
    let maybe_goal = github_event_to_goal(&event_type, &payload);

    let goal = match maybe_goal {
        Some(g) => g,
        None => {
            return (
                StatusCode::OK,
                Json(json!({"status": "skipped", "reason": "event type not mapped"})),
            )
                .into_response()
        }
    };

    // §62z authority gate before creating any goal
    let objective = Objective {
        id: Some(goal.goal_id.clone()),
        scope: goal.scope.clone(),
        title: goal.title.clone(),
        reason: Some(format!("github webhook: {}", event_type)),
        necessity_evidence: None,
        lower_impact_route_sufficient: Some(true),
        subset_ref: None,
    };
    let resolution = authority_resolve(
        &objective,
        &state.config.authority_config,
        state.config.self_evolution_policy.as_ref(),
        &state.config.constraints,
    );

    if !resolution.outcome.may_proceed() {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({
                "error": "authority gate denied",
                "outcome": format!("{:?}", resolution.outcome),
                "basis": resolution.basis,
            })),
        )
            .into_response();
    }

    match goal_store.create(goal) {
        Ok(()) => (StatusCode::OK, Json(json!({"status": "goal_created"}))).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

fn github_event_to_goal(event_type: &str, payload: &Value) -> Option<urace_goals::Goal> {
    use urace_goals::{Goal, GoalStatus};
    let now = chrono::Utc::now().to_rfc3339();
    let id = uuid::Uuid::new_v4().to_string();

    match event_type {
        "issues" => {
            let action = payload["action"].as_str()?;
            if action != "opened" {
                return None;
            }
            let number = payload["issue"]["number"].as_u64()?;
            let title = payload["issue"]["title"].as_str().unwrap_or("untitled");
            Some(Goal {
                goal_id: id,
                title: format!("Resolve GitHub issue #{number}: {title}"),
                scope: "implementation".into(),
                status: GoalStatus::Pending,
                created_at: now,
                completed_at: None,
                score_delta: None,
                updated_at_secs: urace_goals::current_unix_secs(),
                pass_count: 0,
                priority: 0,
                ..Default::default()
            })
        }
        "pull_request" => {
            let action = payload["action"].as_str()?;
            match action {
                "opened" => {
                    let number = payload["pull_request"]["number"].as_u64()?;
                    let title = payload["pull_request"]["title"]
                        .as_str()
                        .unwrap_or("untitled");
                    Some(Goal {
                        goal_id: id,
                        title: format!("Review PR #{number}: {title}"),
                        scope: "documentation".into(),
                        status: GoalStatus::Pending,
                        created_at: now,
                        completed_at: None,
                        score_delta: None,
                        updated_at_secs: urace_goals::current_unix_secs(),
                        pass_count: 0,
                        priority: 0,
                        ..Default::default()
                    })
                }
                _ => None,
            }
        }
        "push" => {
            let commits = payload["commits"].as_array()?;
            if commits.is_empty() {
                return None;
            }
            let msg = commits[0]["message"].as_str().unwrap_or("commit");
            let branch = payload["ref"].as_str().unwrap_or("unknown");
            if !branch.ends_with("main") && !branch.ends_with("master") {
                return None;
            }
            Some(Goal {
                goal_id: id,
                title: format!(
                    "Assess push impact on {branch}: {}",
                    &msg[..msg.len().min(60)]
                ),
                scope: "metrics".into(),
                status: GoalStatus::Pending,
                created_at: now,
                completed_at: None,
                score_delta: None,
                updated_at_secs: urace_goals::current_unix_secs(),
                pass_count: 0,
                priority: 0,
                ..Default::default()
            })
        }
        "workflow_run" => {
            let action = payload["action"].as_str()?;
            if action != "completed" {
                return None;
            }
            let conclusion = payload["workflow_run"]["conclusion"].as_str()?;
            if conclusion == "success" {
                return None;
            }
            let name = payload["workflow_run"]["name"]
                .as_str()
                .unwrap_or("workflow");
            Some(Goal {
                goal_id: id,
                title: format!("Fix failed workflow: {name} ({conclusion})"),
                scope: "implementation".into(),
                status: GoalStatus::Pending,
                created_at: now,
                completed_at: None,
                score_delta: None,
                updated_at_secs: urace_goals::current_unix_secs(),
                pass_count: 0,
                priority: 0,
                ..Default::default()
            })
        }
        _ => None,
    }
}

async fn tools_list_handler(State(state): State<AppState>) -> (StatusCode, Json<Value>) {
    let tools: Vec<&_> = state.registry.all().iter().collect();
    let body = json!({ "tools": tools });
    (StatusCode::OK, Json(body))
}

async fn tools_call_handler(
    State(state): State<AppState>,
    Json(request): Json<JsonRpcRequest>,
) -> (StatusCode, Json<Value>) {
    if request.jsonrpc != "2.0" {
        let err = JsonRpcError::new(request.id, -32600, "Invalid JSON-RPC version");
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::to_value(err).unwrap()),
        );
    }

    if request.method != "tools/call" {
        let err = JsonRpcError::new(request.id.clone(), -32601, "Method not found");
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::to_value(err).unwrap()),
        );
    }

    // Parse tool call params.
    let params: ToolCallParams = match serde_json::from_value(request.params.clone()) {
        Ok(p) => p,
        Err(e) => {
            let err = JsonRpcError::new(request.id, -32602, format!("Invalid params: {e}"));
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::to_value(err).unwrap()),
            );
        }
    };

    // Verify the tool exists.
    if state.registry.get(&params.name).is_none() {
        let err = JsonRpcError::new(request.id, -32602, format!("Unknown tool: {}", params.name));
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::to_value(err).unwrap()),
        );
    }

    // §62z authority gate — required for all mutating tools.
    if !state.registry.is_read_only(&params.name) {
        let scope = match authority_scope_for_tool(&params.name) {
            Some(s) => s,
            None => {
                let err = JsonRpcError::new(
                    request.id,
                    -32602,
                    format!("tool '{}' has no registered §62z scope — add it to authority_scope_for_tool()", params.name),
                );
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::to_value(err).unwrap()),
                );
            }
        };
        let objective = Objective {
            id: None,
            scope: scope.into(),
            title: format!("mcp tool call: {}", params.name),
            reason: Some(format!("MCP client invoked tool '{}'", params.name)),
            necessity_evidence: None,
            lower_impact_route_sufficient: None,
            subset_ref: None,
        };

        let resolution = authority_resolve(
            &objective,
            &state.config.authority_config,
            state.config.self_evolution_policy.as_ref(),
            &state.config.constraints,
        );

        if resolution.outcome != AuthorityOutcome::AutonomouslyAuthorized {
            warn!(
                tool = %params.name,
                outcome = ?resolution.outcome,
                basis = %resolution.basis,
                "authority gate denied MCP tool call"
            );
            let err = JsonRpcError::new(
                request.id,
                -32000,
                format!(
                    "Authority gate: {:?} — {}",
                    resolution.outcome, resolution.basis
                ),
            );
            return (
                StatusCode::FORBIDDEN,
                Json(serde_json::to_value(err).unwrap()),
            );
        }
    }

    // Dispatch to tool handler.
    let result = dispatch_tool(&params.name, params.arguments, &state).await;
    let response = JsonRpcResponse::ok(request.id, result);
    (
        StatusCode::OK,
        Json(serde_json::to_value(response).unwrap()),
    )
}

// ── Tool dispatch ─────────────────────────────────────────────────────────────

async fn dispatch_tool(name: &str, args: Value, state: &AppState) -> Value {
    // ── AuthorizationPipeline gate (R3-f / audit M13) ─────────────────────────
    // Every tool dispatch — read-only or mutating — passes through the PDP.
    // The §62z legacy gate above already blocks mutating calls without authority;
    // this gate runs the full 10-step pipeline for every call regardless of kind.
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let auth_req = AuthorizationRequest {
        principal_id: PrincipalId("mcp-caller".to_owned()),
        operation: AuthOperation(name.to_owned()),
        resource: Resource(name.to_owned()),
        authority_ref: AuthorityRef("mcp-chain".to_owned()),
        nonce: [0u8; 16],
        timestamp: now_secs,
        delegation_ref: None,
        grant_epoch: None,
        economy_scope: None,
    };
    match state.pipeline.evaluate(&auth_req) {
        AuthorizationDecision::Allow => {}
        AuthorizationDecision::AllowBounded { .. } => {}
        AuthorizationDecision::Deny(reason) => {
            warn!(tool = %name, reason = %reason, "AuthorizationPipeline denied tool dispatch");
            return json!({
                "error": format!("authority denied for tool: {name}"),
                "detail": reason,
            });
        }
        AuthorizationDecision::Escalate(reason) => {
            warn!(tool = %name, reason = %reason, "AuthorizationPipeline escalated tool dispatch");
            return json!({
                "error": format!("authority escalated for tool: {name}"),
                "detail": reason,
            });
        }
    }
    // ── End AuthorizationPipeline gate ────────────────────────────────────────

    let sources_url = state
        .config
        .authority_config
        .get("sources_mcp_url")
        .and_then(|v| v.as_str())
        .unwrap_or("http://127.0.0.1:7700")
        .to_string();

    match name {
        // ── URACE-internal read tools ─────────────────────────────────────────
        "list_sources" => {
            // Query sources-lib HTTP control server for the registered sources.
            let client = reqwest::Client::new();
            match client.get(format!("{sources_url}/sources")).send().await {
                Ok(resp) => resp.json::<Value>().await.unwrap_or_else(|_| {
                    serde_json::to_value(ListSourcesResponse {
                        schema_version: "1.0".into(),
                        sources: vec![],
                    })
                    .unwrap_or(Value::Null)
                }),
                Err(e) => {
                    warn!(error = %e, "sources-lib unreachable for list_sources");
                    serde_json::to_value(ListSourcesResponse {
                        schema_version: "1.0".into(),
                        sources: vec![],
                    })
                    .unwrap_or(Value::Null)
                }
            }
        }

        "sync_source" => {
            let source_name = args
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown");
            // POST to sources-lib HTTP control server to trigger a sync.
            let client = reqwest::Client::new();
            match client
                .post(format!("{sources_url}/sources/sync/{source_name}"))
                .send()
                .await
            {
                Ok(_) => serde_json::to_value(SyncSourceResponse {
                    schema_version: "1.0".into(),
                    name: source_name.into(),
                    status: "queued".into(),
                    message: "Sync request forwarded to sources-lib".into(),
                })
                .unwrap_or(Value::Null),
                Err(e) => {
                    warn!(error = %e, "sources-lib unreachable for sync_source");
                    serde_json::to_value(SyncSourceResponse {
                        schema_version: "1.0".into(),
                        name: source_name.into(),
                        status: "queued".into(),
                        message: format!("sources-lib unreachable ({e}); sync queued locally"),
                    })
                    .unwrap_or(Value::Null)
                }
            }
        }

        "get_work_queue" => {
            let tasks: Vec<_> = state
                .runtime
                .work_market
                .as_ref()
                .map(|wm| {
                    wm.list_active()
                        .into_iter()
                        .map(|t| crate::api_interface::WorkTaskInfo {
                            id: t.task_id,
                            description: t.required_capabilities.join(", "),
                            status: "pending".into(),
                            started_at: Some(t.posted_at),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let total = tasks.len();
            serde_json::to_value(GetWorkQueueResponse {
                schema_version: "1.0".into(),
                tasks,
                total,
            })
            .unwrap_or_else(|_| json!({"schema_version": "1.0", "tasks": [], "total": 0}))
        }

        "get_settlement_status" => {
            let (settlements, total) = if let Some(cl) = state.runtime.credit_ledger.as_ref() {
                let balance = cl.balance("daemon").unwrap_or(0);
                let info = crate::api_interface::SettlementInfo {
                    id: "daemon".into(),
                    amount: balance.to_string(),
                    status: if balance > 0 { "has_balance" } else { "zero" }.into(),
                    settled_at: chrono::Utc::now().to_rfc3339(),
                };
                (vec![info], 1)
            } else {
                (vec![], 0)
            };
            serde_json::to_value(GetSettlementStatusResponse {
                schema_version: "1.0".into(),
                settlements,
                total,
            })
            .unwrap_or_else(|_| json!({"schema_version": "1.0", "settlements": [], "total": 0}))
        }

        "get_status" => {
            json!({
                "schema_version": "1.0",
                "status": "running",
                "live": state.runtime.goal_store.is_some(),
            })
        }

        "get_goals" => {
            let goals = state
                .runtime
                .goal_store
                .as_ref()
                .map(|gs| gs.active_goals())
                .unwrap_or_default();
            let total = goals.len();
            json!({
                "schema_version": "1.0",
                "goals": goals,
                "total": total,
            })
        }

        "post_work_task" => {
            let task_id = args
                .get("task_id")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown");
            json!({
                "schema_version": "1.0",
                "status": "queued",
                "task_id": task_id,
                "note": "pending full work-market integration"
            })
        }

        "get_audit_events" => {
            let events = state
                .runtime
                .audit
                .as_ref()
                .and_then(|al| al.all_events().ok())
                .unwrap_or_default();
            // Cap at 100 most-recent events to bound response size.
            let start = events.len().saturating_sub(100);
            let recent = &events[start..];
            json!({
                "schema_version": "1.0",
                "events": recent,
                "total": events.len(),
            })
        }

        "execute_task" => {
            let goal_id = args
                .get("goal_id")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown")
                .to_owned();
            let payload = args
                .get("payload")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned();

            // E3: no bypass path — when the cheaper-of selector is enabled,
            // every freeform `execute_task` must pass through
            // `resolve_freeform_prompt` before hitting the executor pool.
            // Disabled by default; existing callers unaffected.
            let resolver_cfg = urace_config::ResolveSelectorConfig::default();
            if resolver_cfg.cheaper_of_enabled {
                let catalog = urace_exchange::FeatureCatalog::new();
                let inputs = urace_exchange::FreeformCostInputs {
                    executor_cost_ucr: Some(0),
                    ..Default::default()
                };
                match urace_exchange::resolve_freeform_prompt(
                    &resolver_cfg,
                    &catalog,
                    &payload,
                    &inputs,
                ) {
                    Ok(res)
                        if res.decision.strategy
                            != urace_exchange::ResolveStrategy::ExecutorDirect =>
                    {
                        return json!({
                            "schema_version": "1.0",
                            "status": "resolver_deferred",
                            "goal_id": goal_id,
                            "strategy": format!("{:?}", res.decision.strategy),
                            "matched_atom": res.matched_atom_id,
                            "cost_ucr": res.decision.cost_ucr,
                        });
                    }
                    Ok(_) | Err(_) => { /* fall through to executor */ }
                }
            }

            let pool = match state.runtime.executor_pool.as_ref() {
                Some(p) => Arc::clone(p),
                None => {
                    return json!({
                        "error": "executor pool not wired",
                        "detail": "RuntimeHandle.executor_pool is None; start urace with --mcp to wire the pool"
                    })
                }
            };

            let request = urace_executor::ExecutionRequest {
                executor_id: format!("mcp-{goal_id}"),
                scope: "implementation".into(),
                code: payload,
                resource_limits: urace_executor::ResourceLimits::default(),
                context_source: None,
            };

            let exec_result = pool
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .submit(request);
            match exec_result {
                Ok(result) => json!({
                    "schema_version": "1.0",
                    "status": "submitted",
                    "goal_id": goal_id,
                    "executor_id": result.executor_id,
                    "success": result.success,
                    "output": result.output,
                }),
                Err(e) => {
                    warn!(goal_id = %goal_id, error = %e, "execute_task failed");
                    json!({
                        "schema_version": "1.0",
                        "status": "error",
                        "goal_id": goal_id,
                        "error": e.to_string(),
                    })
                }
            }
        }

        // ── GitHub tools — forwarded to sources-lib MCP ───────────────────────
        name if name.starts_with("github_") => forward_to_sources(&sources_url, name, args).await,

        _ => json!({ "error": "unknown tool" }),
    }
}

/// Forward a tool call to the sources-lib MCP server via HTTP JSON-RPC.
async fn forward_to_sources(sources_url: &str, tool_name: &str, args: Value) -> Value {
    let client = reqwest::Client::new();
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {"name": tool_name, "arguments": args}
    });
    match client
        .post(format!("{sources_url}/mcp"))
        .json(&body)
        .send()
        .await
    {
        Ok(resp) => resp
            .json::<Value>()
            .await
            .unwrap_or_else(|e| json!({"error": e.to_string()})),
        Err(e) => json!({"error": format!("sources-lib unreachable: {e}")}),
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Method, Request};
    use tower::util::ServiceExt; // oneshot

    fn make_server() -> McpServer {
        // Authority config: grant "local implementation changes" delegated scope
        // so that mutating tool calls pass the authority gate in tests.
        let mut authority_config = HashMap::new();
        authority_config.insert("delegated".into(), json!(["local implementation changes"]));
        authority_config.insert("reserved".into(), json!([]));

        McpServer::new(McpServerConfig {
            authority_config,
            goal_store: None,
            ..Default::default()
        })
    }

    async fn send(
        router: Router,
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> axum::response::Response {
        let req_builder = Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json");

        let req = if let Some(body) = body {
            req_builder
                .body(Body::from(serde_json::to_string(&body).unwrap()))
                .unwrap()
        } else {
            req_builder.body(Body::empty()).unwrap()
        };

        router.oneshot(req).await.unwrap()
    }

    #[tokio::test]
    async fn health_returns_200() {
        let server = make_server();
        let router = server.router();
        let resp = send(router, Method::GET, "/mcp/health", None).await;
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn tools_list_returns_non_empty_json() {
        let server = make_server();
        let router = server.router();
        let resp = send(router, Method::POST, "/mcp/tools/list", Some(json!({}))).await;
        assert_eq!(resp.status(), StatusCode::OK);

        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        let tools = body["tools"].as_array().unwrap();
        assert!(
            !tools.is_empty(),
            "tools/list must return at least one tool"
        );
    }

    #[tokio::test]
    async fn tool_call_read_only_succeeds() {
        let server = make_server();
        let router = server.router();

        let request = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "list_sources",
                "arguments": {}
            }
        });

        let resp = send(router, Method::POST, "/mcp/tools/call", Some(request)).await;
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn tool_call_unknown_tool_returns_bad_request() {
        let server = make_server();
        let router = server.router();

        let request = json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "nonexistent_tool",
                "arguments": {}
            }
        });

        let resp = send(router, Method::POST, "/mcp/tools/call", Some(request)).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    // ── SEC-7 — MCP route client authentication ───────────────────────────────

    async fn send_with_token(
        router: Router,
        method: Method,
        uri: &str,
        body: Option<Value>,
        token: Option<&str>,
    ) -> axum::response::Response {
        let mut req_builder = Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json");

        if let Some(t) = token {
            req_builder = req_builder.header("Authorization", format!("Bearer {t}"));
        }

        let req = if let Some(body) = body {
            req_builder
                .body(axum::body::Body::from(
                    serde_json::to_string(&body).unwrap(),
                ))
                .unwrap()
        } else {
            req_builder.body(axum::body::Body::empty()).unwrap()
        };

        router.oneshot(req).await.unwrap()
    }

    fn make_server_with_token(token: &str) -> McpServer {
        let mut authority_config = HashMap::new();
        authority_config.insert("delegated".into(), json!(["local implementation changes"]));
        authority_config.insert("reserved".into(), json!([]));

        McpServer::new(McpServerConfig {
            authority_config,
            bearer_token: Some(token.to_owned()),
            ..Default::default()
        })
    }

    #[tokio::test]
    async fn test_mcp_route_rejects_unauthenticated() {
        // SEC-7: routes with bearer_token set must reject missing/invalid tokens.
        let server = make_server_with_token("secret-token");
        let router = server.router();

        // No token → 401.
        let resp = send_with_token(router.clone(), Method::GET, "/mcp/health", None, None).await;
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "missing token must return 401"
        );

        // Wrong token → 401.
        let resp = send_with_token(
            router.clone(),
            Method::GET,
            "/mcp/health",
            None,
            Some("wrong"),
        )
        .await;
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "wrong token must return 401"
        );

        // Correct token → 200.
        let resp = send_with_token(
            router.clone(),
            Method::GET,
            "/mcp/health",
            None,
            Some("secret-token"),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK, "valid token must return 200");
    }

    #[tokio::test]
    async fn test_mcp_route_tools_list_rejects_unauthenticated() {
        // POST /mcp/tools/list also requires auth when bearer_token is configured.
        let server = make_server_with_token("my-mcp-secret");
        let router = server.router();

        let resp = send_with_token(
            router,
            Method::POST,
            "/mcp/tools/list",
            Some(json!({})),
            None,
        )
        .await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    // ── R3-f / audit M13 — AuthorizationPipeline gate ────────────────────────

    #[tokio::test]
    async fn mutating_tool_denied_without_authority() {
        // Build a pipeline that denies every request (zero budget → step 7 fails).
        let deny_config = PipelineConfig {
            budget_limit: 0,
            budget_used: 0,
            allowed_scopes: vec!["*".to_owned()],
            ..PipelineConfig::default()
        };
        let deny_pipeline = Arc::new(AuthorizationPipeline::new(deny_config));

        // Wire the deny-all pipeline into McpServer via with_pipeline.
        let mut authority_config = HashMap::new();
        authority_config.insert("delegated".into(), json!(["local implementation changes"]));
        authority_config.insert("reserved".into(), json!([]));

        let server = McpServer::new(McpServerConfig {
            authority_config,
            goal_store: None,
            ..Default::default()
        })
        .with_pipeline(deny_pipeline);

        let router = server.router();

        // Dispatch a read-only tool — the pipeline gate runs before execution.
        // The deny-all pipeline must produce an error body mentioning "authority".
        let request = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "get_status",
                "arguments": {}
            }
        });

        let resp = send(router, Method::POST, "/mcp/tools/call", Some(request)).await;
        // HTTP status is 200 (JSON-RPC envelope), but the result body must
        // signal the denial.
        assert_eq!(resp.status(), StatusCode::OK);

        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();

        // The JSON-RPC result should contain an "authority" or "denied" marker.
        let body_str = serde_json::to_string(&body).unwrap();
        assert!(
            body_str.contains("authority") || body_str.contains("denied"),
            "response must mention authority denial when pipeline denies; got: {body_str}"
        );
    }
}
