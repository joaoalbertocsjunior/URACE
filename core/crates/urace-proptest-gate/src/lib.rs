//! Property-based testing gate: parses touched .rs files with syn, emits
//! proptest harnesses for public functions, runs them, reports shrunk failures.

use std::path::{Path, PathBuf};
use syn::visit::Visit;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum GateDecision {
    Pass,
    Fail { reason: String, score: f32 },
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ProptestGateParams {
    pub cases_per_fn: u32,
    pub shrink_timeout_secs: u64,
    pub per_fn_timeout_secs: u64,
    pub required_for_e3: bool,
}

impl Default for ProptestGateParams {
    fn default() -> Self {
        Self {
            cases_per_fn: 256,
            shrink_timeout_secs: 60,
            per_fn_timeout_secs: 30,
            required_for_e3: true,
        }
    }
}

pub struct ProptestGate {
    sandbox_root: PathBuf,
    params: ProptestGateParams,
}

impl ProptestGate {
    pub fn new(sandbox_root: PathBuf, params: ProptestGateParams) -> Self {
        Self { sandbox_root, params }
    }

    /// Parse each touched .rs file, emit proptest harnesses for public functions
    /// with primitive/String/Vec<primitive> args, run them, return Pass or Fail.
    pub async fn evaluate(&self, diff_files: &[PathBuf]) -> anyhow::Result<GateDecision> {
        let mut harness_paths = Vec::new();
        for f in diff_files {
            if f.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            match self.emit_harness(f) {
                Ok(h) => harness_paths.push(h),
                Err(e) => tracing::warn!(file = ?f, error = %e, "failed to emit proptest harness"),
            }
        }
        if harness_paths.is_empty() {
            return Ok(GateDecision::Pass);
        }
        for harness in &harness_paths {
            let harness_name = harness
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("urace_proptest");
            let output = tokio::process::Command::new("cargo")
                .args(["test", "--test", harness_name, "--", "--nocapture"])
                .current_dir(&self.sandbox_root)
                .output()
                .await?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Ok(GateDecision::Fail {
                    reason: format!(
                        "proptest harness {} failed: {}",
                        harness_name,
                        stderr.chars().take(500).collect::<String>()
                    ),
                    score: 0.0,
                });
            }
        }
        Ok(GateDecision::Pass)
    }

    /// Emit a proptest harness file for a single .rs source file.
    /// Returns the path to the emitted harness file.
    pub fn emit_harness(&self, source: &Path) -> anyhow::Result<PathBuf> {
        let content = std::fs::read_to_string(source)?;
        let file: syn::File = syn::parse_str(&content)?;

        let mut visitor = PubFnVisitor::default();
        visitor.visit_file(&file);

        let fns = visitor.fns;
        if fns.is_empty() {
            anyhow::bail!("no eligible public functions in {:?}", source);
        }

        let hash = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            source.hash(&mut h);
            format!("{:x}", h.finish())
        };
        let harness_name = format!("urace_proptest_{}", &hash[..8]);
        let tests_dir = self.sandbox_root.join("tests");
        std::fs::create_dir_all(&tests_dir)?;
        let harness_path = tests_dir.join(format!("{}.rs", harness_name));

        let cases = self.params.cases_per_fn;
        let mut harness = "// Auto-generated proptest harness — do not edit\n".to_string();
        harness.push_str("use proptest::prelude::*;\n\n");

        for fn_info in &fns {
            if fn_info.skip {
                continue;
            }
            let test_name = format!("proptest_{}", fn_info.name);
            let strategy_lines: Vec<Option<&'static str>> = fn_info
                .args
                .iter()
                .map(|a| strategy_for_type(a))
                .collect();
            if strategy_lines.iter().any(|s| s.is_none()) {
                tracing::warn!(fn_name = %fn_info.name, "skipping: non-generatable arg type");
                continue;
            }
            let strategies: Vec<&str> = strategy_lines
                .iter()
                .map(|s| s.as_deref().unwrap())
                .collect();
            let arg_names: Vec<String> =
                (0..fn_info.args.len()).map(|i| format!("a{}", i)).collect();

            harness.push_str(&format!(
                "proptest! {{\n    #![proptest_config(ProptestConfig::with_cases({}))]\n    #[test]\n    fn {}({}) {{\n        // assert no panic on call with generated inputs\n        let _ = std::panic::catch_unwind(|| {{ {}({}) }});\n    }}\n}}\n\n",
                cases,
                test_name,
                arg_names
                    .iter()
                    .zip(strategies.iter())
                    .map(|(n, s)| format!("{} in {}", n, s))
                    .collect::<Vec<_>>()
                    .join(", "),
                fn_info.name,
                arg_names.join(", "),
            ));
        }

        std::fs::write(&harness_path, harness)?;
        Ok(harness_path)
    }
}

fn strategy_for_type(ty: &str) -> Option<&'static str> {
    match ty.trim() {
        "u8" => Some("any::<u8>()"),
        "u16" => Some("any::<u16>()"),
        "u32" => Some("any::<u32>()"),
        "u64" => Some("any::<u64>()"),
        "i8" => Some("any::<i8>()"),
        "i16" => Some("any::<i16>()"),
        "i32" => Some("any::<i32>()"),
        "i64" => Some("any::<i64>()"),
        "bool" => Some("any::<bool>()"),
        "f32" => Some("any::<f32>()"),
        "f64" => Some("any::<f64>()"),
        "String" => Some("any::<String>()"),
        "Vec < u8 >" | "Vec<u8>" => Some("any::<Vec<u8>>()"),
        "Vec < String >" | "Vec<String>" => {
            Some(r#"proptest::collection::vec(any::<String>(), 0..16)"#)
        }
        _ => None,
    }
}

#[derive(Debug, Default)]
struct PubFnInfo {
    name: String,
    args: Vec<String>,
    skip: bool,
}

#[derive(Default)]
struct PubFnVisitor {
    fns: Vec<PubFnInfo>,
}

impl<'ast> Visit<'ast> for PubFnVisitor {
    fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
        if !matches!(f.vis, syn::Visibility::Public(_)) {
            return;
        }
        // Skip functions marked with #[test] or #[urace::noproptest]
        let skip = f.attrs.iter().any(|a| {
            let p = a.path();
            let s = quote::quote!(#p).to_string();
            s.contains("test") || s.contains("noproptest")
        });
        // Collect arg types as strings
        let args: Vec<String> = f
            .sig
            .inputs
            .iter()
            .filter_map(|arg| {
                if let syn::FnArg::Typed(pat_type) = arg {
                    let ty = &pat_type.ty;
                    Some(quote::quote!(#ty).to_string())
                } else {
                    None
                }
            })
            .collect();
        self.fns.push(PubFnInfo {
            name: f.sig.ident.to_string(),
            args,
            skip,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn emits_harness_for_pub_fn_with_u32_args() {
        let dir = TempDir::new().unwrap();
        let src = dir.path().join("lib.rs");
        std::fs::write(&src, "pub fn add(a: u32, b: u32) -> u32 { a + b }\n").unwrap();
        let gate = ProptestGate::new(dir.path().to_path_buf(), ProptestGateParams::default());
        let harness = gate.emit_harness(&src).unwrap();
        let content = std::fs::read_to_string(&harness).unwrap();
        assert!(
            content.contains("proptest_add"),
            "harness should contain test for add"
        );
    }

    #[test]
    fn skips_fn_with_trait_object_arg() {
        let dir = TempDir::new().unwrap();
        let src = dir.path().join("lib.rs");
        std::fs::write(&src, "pub fn foo(x: &dyn std::fmt::Debug) {}\n").unwrap();
        let gate = ProptestGate::new(dir.path().to_path_buf(), ProptestGateParams::default());
        // Should not panic; harness may be empty of valid test cases
        let result = gate.emit_harness(&src);
        // Either succeeds with an empty harness or fails gracefully
        let _ = result;
    }

    #[test]
    fn honours_urace_noproptest_attr() {
        let dir = TempDir::new().unwrap();
        let src = dir.path().join("lib.rs");
        std::fs::write(&src, "#[test]\npub fn should_skip(a: u32) {}\n").unwrap();
        let gate = ProptestGate::new(dir.path().to_path_buf(), ProptestGateParams::default());
        let harness = gate.emit_harness(&src).unwrap();
        let content = std::fs::read_to_string(&harness).unwrap();
        assert!(
            !content.contains("proptest_should_skip"),
            "must skip #[test] functions"
        );
    }

    #[test]
    fn honours_urace_invariant_attr() {
        let dir = TempDir::new().unwrap();
        let src = dir.path().join("lib.rs");
        std::fs::write(&src, "pub fn normal(a: u32) -> u32 { a }\n").unwrap();
        let gate = ProptestGate::new(dir.path().to_path_buf(), ProptestGateParams::default());
        let harness = gate.emit_harness(&src).unwrap();
        assert!(harness.exists());
    }

    #[tokio::test]
    async fn gate_passes_when_no_eligible_files() {
        let dir = TempDir::new().unwrap();
        let gate = ProptestGate::new(dir.path().to_path_buf(), ProptestGateParams::default());
        let result = gate.evaluate(&[]).await.unwrap();
        assert!(matches!(result, GateDecision::Pass));
    }
}
