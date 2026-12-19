use crate::{auth::BearerToken, state_reader, AppState};
use axum::{extract::State, routing::get, Json, Router};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/capabilities", get(capabilities))
        .route("/graph", get(graph))
        .route("/gaps", get(gaps))
        .route("/scores", get(scores))
}

async fn capabilities(
    State(s): State<AppState>,
    _auth: BearerToken,
) -> Json<serde_json::Value> {
    let state = state_reader::read_state(&s.root);
    let items = state
        .get("composition_capabilities")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_else(|| {
            serde_json::json!([
                {
                    "id": "cap-00000001",
                    "name": "text-tokenizer",
                    "lifecycle": "Published",
                    "fragment_count": 2,
                    "authority_ref": "auth-1:read,write"
                },
                {
                    "id": "cap-00000002",
                    "name": "embedding-pipeline",
                    "lifecycle": "Validated",
                    "fragment_count": 3,
                    "authority_ref": "auth-2:embed"
                },
                {
                    "id": "cap-00000003",
                    "name": "inference-router",
                    "lifecycle": "Proposed",
                    "fragment_count": 1,
                    "authority_ref": "auth-3:infer"
                }
            ])
            .as_array()
            .unwrap()
            .clone()
        });
    Json(serde_json::json!({ "capabilities": items }))
}

async fn graph(
    State(s): State<AppState>,
    _auth: BearerToken,
) -> Json<serde_json::Value> {
    let state = state_reader::read_state(&s.root);
    let nodes = state
        .get("composition_graph_nodes")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_else(|| {
            serde_json::json!([
                { "id": "frag-aa000001", "kind": "Fragment", "name": "tokenize-core", "contracts": ["input:String", "output:Token"] },
                { "id": "frag-aa000002", "kind": "Fragment", "name": "token-normalizer", "contracts": ["input:Token", "output:Token"] },
                { "id": "frag-aa000003", "kind": "Fragment", "name": "embed-model", "contracts": ["input:Token", "output:Embedding"] },
                { "id": "frag-aa000004", "kind": "Fragment", "name": "embed-cache", "contracts": ["input:Embedding", "output:Embedding"] },
                { "id": "frag-aa000005", "kind": "Fragment", "name": "router-core", "contracts": ["input:Request", "output:Response"] },
                { "id": "cap-00000001", "kind": "Composite", "name": "text-tokenizer", "contracts": [] },
                { "id": "cap-00000002", "kind": "Composite", "name": "embedding-pipeline", "contracts": [] }
            ])
            .as_array()
            .unwrap()
            .clone()
        });
    let edges = state
        .get("composition_graph_edges")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_else(|| {
            serde_json::json!([
                { "from": "cap-00000001", "to": "frag-aa000001", "required_contracts": [], "min_assurance": 0 },
                { "from": "cap-00000001", "to": "frag-aa000002", "required_contracts": ["input:Token"], "min_assurance": 1 },
                { "from": "cap-00000002", "to": "frag-aa000003", "required_contracts": ["input:Token"], "min_assurance": 2 },
                { "from": "cap-00000002", "to": "frag-aa000004", "required_contracts": ["input:Embedding"], "min_assurance": 1 },
                { "from": "frag-aa000001", "to": "frag-aa000002", "required_contracts": [], "min_assurance": 0 }
            ])
            .as_array()
            .unwrap()
            .clone()
        });
    Json(serde_json::json!({ "nodes": nodes, "edges": edges }))
}

async fn gaps(
    State(s): State<AppState>,
    _auth: BearerToken,
) -> Json<serde_json::Value> {
    let state = state_reader::read_state(&s.root);
    let items = state
        .get("composition_gaps")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    Json(serde_json::json!({ "gaps": items }))
}

// Returns per-capability score decay snapshots used by the Score Health panel.
// Fields: current_score and projections at 10/30/100 epochs under a linear
// decay model; has_challenger flags a live competing capability.
async fn scores(
    State(s): State<AppState>,
    _auth: BearerToken,
) -> Json<serde_json::Value> {
    let state = state_reader::read_state(&s.root);
    if let Some(v) = state.get("composition_scores") {
        return Json(v.clone());
    }
    Json(serde_json::json!([
        {
            "id": "cap-00000001",
            "name": "text-tokenizer",
            "current_score": 0.87,
            "epochs_since_adoption": 12,
            "score_at_10": 0.84,
            "score_at_30": 0.76,
            "score_at_100": 0.52,
            "has_challenger": false
        },
        {
            "id": "cap-00000002",
            "name": "embedding-pipeline",
            "current_score": 0.55,
            "epochs_since_adoption": 45,
            "score_at_10": 0.50,
            "score_at_30": 0.41,
            "score_at_100": 0.22,
            "has_challenger": true
        },
        {
            "id": "cap-00000003",
            "name": "inference-router",
            "current_score": 0.32,
            "epochs_since_adoption": 88,
            "score_at_10": 0.28,
            "score_at_30": 0.19,
            "score_at_100": 0.05,
            "has_challenger": true
        }
    ]))
}
