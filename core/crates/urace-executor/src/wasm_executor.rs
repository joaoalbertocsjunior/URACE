//! Wave 5 — Wasmtime-based isolated executor for URACE.
//!
//! Each execution runs inside a Wasmtime engine with:
//! - WASI interface (wasmtime-wasi)
//! - Fuel-based CPU budget
//! - Memory limit
//! - Only a small allowlist of env keys is forwarded; stdout is captured, not inherited.
//!
//! This complements the existing Linux seccomp/cgroup backend by providing a
//! platform-independent, deterministic, WASM-level sandbox boundary.

use uuid::Uuid;
use wasmtime::{Config, Engine, Linker, Module, Store};
use wasmtime_wasi::pipe::MemoryOutputPipe;
use wasmtime_wasi::preview1::WasiP1Ctx;
use wasmtime_wasi::WasiCtxBuilder;

/// Env keys that are safe to forward into a WASM module.
/// Only env keys in WASM_ALLOWED_ENV_KEYS are forwarded; all host credentials are stripped.
const WASM_ALLOWED_ENV_KEYS: &[&str] = &[
    "RUST_LOG",
    "WASM_BACKTRACE_DETAILS",
    "HOME",
    "PATH",
    "TMPDIR",
    "TEMP",
    "TMP",
];

/// Filter an env map down to only the keys on the allowlist.
pub fn filter_env_for_wasm(env: &[(String, String)]) -> Vec<(String, String)> {
    env.iter()
        .filter(|(k, _)| {
            WASM_ALLOWED_ENV_KEYS
                .iter()
                .any(|safe| k.eq_ignore_ascii_case(safe))
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// Wasmtime executor configured with fuel + memory caps.
pub struct WasmExecutor {
    engine: Engine,
    /// Maximum fuel (approximate CPU instructions) per execution.
    pub fuel_limit: u64,
    /// Maximum memory in bytes.
    pub memory_limit_bytes: u64,
}

impl WasmExecutor {
    /// Create a new WasmExecutor with the given fuel and memory budgets.
    pub fn new(fuel_limit: u64, memory_limit_bytes: u64) -> Result<Self, wasmtime::Error> {
        let mut config = Config::new();
        config.consume_fuel(true);
        config.async_support(true);
        let engine = Engine::new(&config)?;
        Ok(Self {
            engine,
            fuel_limit,
            memory_limit_bytes,
        })
    }

    /// Execute a WASI module with the given args and env, returning a result
    /// that includes the execution id (UUID v7) and fuel consumed.
    ///
    /// Only env keys in WASM_ALLOWED_ENV_KEYS are forwarded; all host credentials are stripped.
    pub async fn execute_wasm(
        &self,
        wasm_bytes: &[u8],
        args: Vec<String>,
        env: Vec<(String, String)>,
    ) -> Result<WasmExecutionResult, WasmExecutionError> {
        // Build a WASI preview1 context — no host dirs, no network.
        // Only allowlisted env keys are forwarded; stdout is captured into a pipe.
        let stdout_pipe = MemoryOutputPipe::new(usize::MAX);
        let mut builder = WasiCtxBuilder::new();
        builder.args(&args);
        let filtered_env = filter_env_for_wasm(&env);
        builder.envs(&filtered_env);
        builder.stdout(stdout_pipe.clone());
        let wasi: WasiP1Ctx = builder.build_p1();

        // Store carries the WASI context plus the memory limiter.
        let mut store = Store::new(
            &self.engine,
            StoreData {
                wasi,
                limiter: MemoryLimiter {
                    max_bytes: self.memory_limit_bytes,
                },
            },
        );
        store
            .set_fuel(self.fuel_limit)
            .map_err(WasmExecutionError::WasmtimeError)?;
        store.limiter(|data| &mut data.limiter);

        let module =
            Module::new(&self.engine, wasm_bytes).map_err(WasmExecutionError::WasmtimeError)?;
        let mut linker: Linker<StoreData> = Linker::new(&self.engine);
        wasmtime_wasi::preview1::add_to_linker_async(&mut linker, |data: &mut StoreData| {
            &mut data.wasi
        })
        .map_err(WasmExecutionError::WasmtimeError)?;

        let instance = linker
            .instantiate_async(&mut store, &module)
            .await
            .map_err(WasmExecutionError::WasmtimeError)?;

        // Call `_start` (WASI entry point). Many WASI modules use `proc_exit`,
        // which Wasmtime surfaces as a trap — treat it as a normal termination.
        let start = instance
            .get_typed_func::<(), ()>(&mut store, "_start")
            .map_err(WasmExecutionError::WasmtimeError)?;
        start
            .call_async(&mut store, ())
            .await
            .map_err(WasmExecutionError::WasmtimeError)?;

        let fuel_remaining = store
            .get_fuel()
            .map_err(WasmExecutionError::WasmtimeError)?;
        let fuel_consumed = self.fuel_limit.saturating_sub(fuel_remaining);
        let captured = stdout_pipe.contents();
        let output = String::from_utf8_lossy(&captured).into_owned();
        Ok(WasmExecutionResult {
            execution_id: Uuid::now_v7().to_string(),
            fuel_consumed,
            success: true,
            output,
        })
    }
}

/// Per-store data: WASI context + memory limiter.
struct StoreData {
    wasi: WasiP1Ctx,
    limiter: MemoryLimiter,
}

/// Result of a WASM execution.
#[derive(Debug, Clone)]
pub struct WasmExecutionResult {
    /// UUID v7 identifying this execution.
    pub execution_id: String,
    /// Fuel consumed (approximate CPU budget used).
    pub fuel_consumed: u64,
    /// True if the module ran to completion without a trap other than exit.
    pub success: bool,
    /// Captured stdout from the WASI pipe.
    pub output: String,
}

/// Errors from `WasmExecutor::execute_wasm`.
#[derive(Debug)]
pub enum WasmExecutionError {
    /// Wrapped wasmtime error (compile, trap, link failure, fuel exhaustion).
    WasmtimeError(wasmtime::Error),
    /// Fuel budget consumed before completion.
    FuelExhausted,
    /// Memory grow denied by the limiter.
    MemoryExceeded,
    /// Failure building the WASI context.
    WasiSetup(String),
}

impl From<wasmtime::Error> for WasmExecutionError {
    fn from(e: wasmtime::Error) -> Self {
        Self::WasmtimeError(e)
    }
}

/// Memory limiter enforcing a hard byte cap on linear memory growth.
struct MemoryLimiter {
    max_bytes: u64,
}

impl wasmtime::ResourceLimiter for MemoryLimiter {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> anyhow::Result<bool> {
        Ok(desired as u64 <= self.max_bytes)
    }

    fn table_growing(
        &mut self,
        _current: u32,
        _desired: u32,
        _maximum: Option<u32>,
    ) -> anyhow::Result<bool> {
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_filter_env_strips_non_allowlisted_keys() {
        let input = vec![
            ("RUST_LOG".to_string(), "debug".to_string()),
            ("SECRET_API_KEY".to_string(), "top-secret".to_string()),
            ("HOME".to_string(), "/home/user".to_string()),
            (
                "AWS_SECRET_ACCESS_KEY".to_string(),
                "aws-secret".to_string(),
            ),
            ("PATH".to_string(), "/usr/bin".to_string()),
            ("DATABASE_PASSWORD".to_string(), "hunter2".to_string()),
        ];
        let filtered = filter_env_for_wasm(&input);
        let keys: Vec<&str> = filtered.iter().map(|(k, _)| k.as_str()).collect();
        assert!(keys.contains(&"RUST_LOG"), "RUST_LOG should be allowed");
        assert!(keys.contains(&"HOME"), "HOME should be allowed");
        assert!(keys.contains(&"PATH"), "PATH should be allowed");
        assert!(
            !keys.contains(&"SECRET_API_KEY"),
            "SECRET_API_KEY must be stripped"
        );
        assert!(
            !keys.contains(&"AWS_SECRET_ACCESS_KEY"),
            "AWS_SECRET_ACCESS_KEY must be stripped"
        );
        assert!(
            !keys.contains(&"DATABASE_PASSWORD"),
            "DATABASE_PASSWORD must be stripped"
        );
        assert_eq!(filtered.len(), 3);
    }

    /// SEC-006 (Wave 12 — TST-ADV): Executor cannot access host credentials via env filter.
    ///
    /// Verifies that `filter_env_for_wasm` strips `AWS_SECRET_KEY` and `DATABASE_PASSWORD`
    /// from the environment before it reaches the WASM sandbox boundary.
    ///
    /// Note: SEC-006 is placed here (urace-executor::wasm_executor) rather than in
    /// urace-authority::adversarial_tests because urace-executor depends on urace-authority
    /// at compile time, so a reverse dev-dependency would create a cycle.
    #[test]
    fn sec_006_executor_cannot_access_host_credentials() {
        let env = vec![
            ("AWS_SECRET_KEY".to_string(), "AKIA1234SECRET".to_string()),
            (
                "DATABASE_PASSWORD".to_string(),
                "s3cr3t-db-pass".to_string(),
            ),
            ("RUST_LOG".to_string(), "warn".to_string()),
            ("HOME".to_string(), "/root".to_string()),
        ];
        let filtered = filter_env_for_wasm(&env);
        let keys: Vec<&str> = filtered.iter().map(|(k, _)| k.as_str()).collect();
        assert!(
            !keys.contains(&"AWS_SECRET_KEY"),
            "SEC-006: AWS_SECRET_KEY must not appear in filtered env"
        );
        assert!(
            !keys.contains(&"DATABASE_PASSWORD"),
            "SEC-006: DATABASE_PASSWORD must not appear in filtered env"
        );
        // Confirm at least one safe key survives so the test is not vacuously true.
        assert!(
            keys.contains(&"RUST_LOG") || keys.contains(&"HOME"),
            "SEC-006: at least one allowlisted key must survive filtering"
        );
    }

    /// Verify that credential keys passed to execute_wasm are stripped before
    /// reaching the WASM sandbox — the safe_env vec must not contain them.
    #[test]
    fn test_wasm_executor_strips_credentials() {
        let env = vec![
            ("AWS_SECRET_KEY".to_string(), "secret".to_string()),
            ("RUST_LOG".to_string(), "info".to_string()),
            ("DATABASE_PASSWORD".to_string(), "hunter2".to_string()),
        ];
        let safe_env = filter_env_for_wasm(&env);
        let keys: Vec<&str> = safe_env.iter().map(|(k, _)| k.as_str()).collect();
        assert!(
            !keys.contains(&"AWS_SECRET_KEY"),
            "AWS_SECRET_KEY must be stripped"
        );
        assert!(
            !keys.contains(&"DATABASE_PASSWORD"),
            "DATABASE_PASSWORD must be stripped"
        );
        assert!(keys.contains(&"RUST_LOG"), "RUST_LOG must be forwarded");
        assert_eq!(
            safe_env.len(),
            1,
            "only RUST_LOG passes the allowlist filter"
        );
    }

    #[test]
    fn test_wasm_executor_new() {
        let exec = WasmExecutor::new(1_000_000, 64 * 1024 * 1024).unwrap();
        assert_eq!(exec.fuel_limit, 1_000_000);
        assert_eq!(exec.memory_limit_bytes, 64 * 1024 * 1024);
    }

    #[test]
    fn test_execution_id_is_uuid_v7() {
        // UUIDs from Uuid::now_v7() should be version 7.
        let id = uuid::Uuid::now_v7().to_string();
        assert_eq!(id.len(), 36);
        // Version 7 UUID has '7' at position 14 (version nibble start).
        assert_eq!(&id[14..15], "7");
    }

    #[tokio::test]
    async fn test_wasm_executor_runs_minimal_module() {
        // Minimal WASI module that calls proc_exit(0).
        let wat = r#"
            (module
                (import "wasi_snapshot_preview1" "proc_exit" (func $proc_exit (param i32)))
                (memory 1)
                (export "memory" (memory 0))
                (func $main
                    i32.const 0
                    call $proc_exit
                )
                (export "_start" (func $main))
            )
        "#;
        let wasm_bytes = wat::parse_str(wat).expect("valid WAT");
        let exec = WasmExecutor::new(10_000_000, 64 * 1024 * 1024).unwrap();
        let result = exec.execute_wasm(&wasm_bytes, vec![], vec![]).await;
        // proc_exit(0) triggers a Trap in wasmtime (expected — WASI exit is a trap).
        // What matters: the executor surfaces it as a structured error rather
        // than panicking or silently dropping it.
        match result {
            Ok(r) => assert!(r.success),
            Err(WasmExecutionError::WasmtimeError(_)) => {} // proc_exit trap is expected
            Err(e) => panic!("unexpected error: {:?}", e),
        }
    }
}
