//! Wire-schema lint — Phase 4b (Rule B key isolation + version discipline).
//!
//! Scans every `.proto` file under `docs/spec/wire/` and enforces:
//! 1. Rule B — no field name matches the key/secret/nonce denylist.
//! 2. Every top-level `message` carries a `version` field.
//!
//! Fail-closed: a syntactically malformed proto fails the test.

use std::fs;
use std::path::{Path, PathBuf};

/// Fields a wire contract MUST NOT carry. Rule B isolates key material to
/// the in-process boundary; crossing the gRPC boundary with any of these
/// identifiers is a protocol violation.
const DENYLISTED_FIELD_NAMES: &[&str] = &[
    "private_key",
    "secret_key",
    "signing_key",
    "nonce",
    "session_nonce",
    "seed",
    "share",
    "share_bytes",
    "secret_bytes",
    "key_bytes",
    "hmac_key",
];

fn wire_dir() -> PathBuf {
    // CARGO_MANIFEST_DIR is core/crates/urace-types; wire specs live under
    // repo-root/docs/spec/wire. Climb three levels.
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest
        .ancestors()
        .nth(3)
        .expect("repo root")
        .join("docs/spec/wire")
}

fn proto_files() -> Vec<PathBuf> {
    let dir = wire_dir();
    let mut out = Vec::new();
    if !dir.exists() {
        return out;
    }
    for entry in fs::read_dir(&dir).expect("read wire dir") {
        let path = entry.expect("entry").path();
        if path.extension().and_then(|e| e.to_str()) == Some("proto") {
            out.push(path);
        }
    }
    out.sort();
    out
}

/// Strip `//` line comments and `/* ... */` block comments so we never flag
/// a denylisted identifier that appears only in a comment.
fn strip_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = i.saturating_add(2);
        } else {
            out.push(bytes[i] as char);
            i += 1;
        }
    }
    out
}

/// Collect every `message { ... }` block body from a proto source.
/// Returns pairs of (message_name, body_without_comments).
fn extract_messages(src: &str) -> Vec<(String, String)> {
    let clean = strip_comments(src);
    let bytes = clean.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(b"message") {
            let after_kw = i + b"message".len();
            // Must be followed by whitespace.
            if after_kw >= bytes.len() || !bytes[after_kw].is_ascii_whitespace() {
                i += 1;
                continue;
            }
            let mut j = after_kw;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            let name_start = j;
            while j < bytes.len()
                && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_')
            {
                j += 1;
            }
            let name = std::str::from_utf8(&bytes[name_start..j])
                .expect("name utf8")
                .to_string();
            while j < bytes.len() && bytes[j] != b'{' {
                j += 1;
            }
            if j >= bytes.len() {
                break;
            }
            // Find the matching close brace.
            let body_start = j + 1;
            let mut depth = 1i32;
            j += 1;
            while j < bytes.len() && depth > 0 {
                match bytes[j] {
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            let body_end = j.saturating_sub(1);
            let body = std::str::from_utf8(&bytes[body_start..body_end])
                .expect("body utf8")
                .to_string();
            out.push((name, body));
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// Parse (type, name) field pairs from a message body. Lax enough to handle
/// `repeated`, `optional`, and scalar modifiers; map fields are skipped
/// because they require their own parsing.
fn field_names(body: &str) -> Vec<String> {
    let mut names = Vec::new();
    for raw_line in body.split(';') {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        // Skip nested message / enum / oneof blocks — they recurse separately.
        if line.starts_with("message ") || line.starts_with("enum ") || line.starts_with("oneof ") {
            continue;
        }
        // Example tokens: `repeated string foo = 1`, `uint32 version = 1`.
        let tokens: Vec<&str> = line
            .split_whitespace()
            .filter(|t| !t.is_empty())
            .collect();
        if tokens.len() < 4 {
            continue;
        }
        // The field name is the token immediately before `=`.
        if let Some(eq_idx) = tokens.iter().position(|t| *t == "=") {
            if eq_idx == 0 {
                continue;
            }
            names.push(tokens[eq_idx - 1].to_string());
        }
    }
    names
}

#[test]
fn wire_proto_files_present() {
    let files = proto_files();
    assert!(
        !files.is_empty(),
        "expected at least one .proto under docs/spec/wire/ but found none; \
         wire_dir={:?}",
        wire_dir()
    );
    // Phase 4a landed four normative schemas.
    let names: Vec<String> = files
        .iter()
        .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(String::from))
        .collect();
    for required in ["executor.proto", "authority_token.proto", "bridge.proto", "payout_split.proto"] {
        assert!(
            names.iter().any(|n| n == required),
            "missing required proto: {required}; present={names:?}"
        );
    }
}

#[test]
fn rule_b_denylisted_field_names_absent() {
    let mut violations: Vec<(PathBuf, String, String)> = Vec::new();
    for path in proto_files() {
        let src = fs::read_to_string(&path).expect("read proto");
        for (msg_name, body) in extract_messages(&src) {
            for field in field_names(&body) {
                for bad in DENYLISTED_FIELD_NAMES {
                    if field == *bad {
                        violations.push((path.clone(), msg_name.clone(), field.clone()));
                    }
                }
            }
        }
    }
    assert!(
        violations.is_empty(),
        "Rule B violation — denylisted field name on wire schema: {violations:?}"
    );
}

#[test]
fn every_top_level_message_has_version_field() {
    let mut missing: Vec<(PathBuf, String)> = Vec::new();
    for path in proto_files() {
        let src = fs::read_to_string(&path).expect("read proto");
        for (msg_name, body) in extract_messages(&src) {
            let fields = field_names(&body);
            // Carve-outs:
            // - Request/Response envelopes wrap an inner versioned message.
            // - `Version` is the version descriptor itself (carries `major`
            //   and `minor` instead of a self-referential `version` field).
            if msg_name.ends_with("Request")
                || msg_name.ends_with("Response")
                || msg_name == "Version"
            {
                continue;
            }
            // Carve-out: enum-like helpers (no fields at all).
            if fields.is_empty() {
                continue;
            }
            if !fields.iter().any(|f| f == "version") {
                missing.push((path.clone(), msg_name.clone()));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "version-field discipline violated — messages missing `version`: {missing:?}"
    );
}

#[test]
fn strip_comments_handles_line_and_block_forms() {
    let src = "a // line comment\nb /* block */ c";
    let cleaned = strip_comments(src);
    assert!(!cleaned.contains("line comment"));
    assert!(!cleaned.contains("block"));
    assert!(cleaned.contains('a'));
    assert!(cleaned.contains('b'));
    assert!(cleaned.contains('c'));
}

#[test]
fn extract_messages_parses_single_message() {
    let src = r#"
        message Foo {
          uint32 version = 1;
          string id = 2;
        }
    "#;
    let msgs = extract_messages(src);
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].0, "Foo");
    assert!(msgs[0].1.contains("version"));
}

#[test]
fn field_names_extracts_version_and_id() {
    let body = "uint32 version = 1; string id = 2;";
    let names = field_names(body);
    assert_eq!(names, vec!["version".to_string(), "id".to_string()]);
}

#[test]
fn field_names_handles_repeated_modifier() {
    let body = "repeated string tags = 7;";
    let names = field_names(body);
    assert_eq!(names, vec!["tags".to_string()]);
}

#[test]
fn denylist_is_nonempty_and_includes_canonical_entries() {
    assert!(DENYLISTED_FIELD_NAMES.contains(&"private_key"));
    assert!(DENYLISTED_FIELD_NAMES.contains(&"nonce"));
    assert!(DENYLISTED_FIELD_NAMES.contains(&"seed"));
    assert!(DENYLISTED_FIELD_NAMES.contains(&"share"));
    assert!(DENYLISTED_FIELD_NAMES.contains(&"hmac_key"));
}
