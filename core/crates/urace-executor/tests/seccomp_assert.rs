// Sprint 68 — seccomp assert integration test.
// Runs in its own process so installing the filter does not affect other tests.

#[test]
#[cfg(target_os = "linux")]
fn seccomp_assert_active_after_install() {
    let result = urace_executor::seccomp::install_seccomp_filter();
    urace_executor::seccomp::assert_sandbox_active(result, true)
        .expect("seccomp should be active after install");
}

// Non-Linux: a no-op install result should always pass the assertion.
#[test]
#[cfg(not(target_os = "linux"))]
fn seccomp_assert_noop_on_non_linux() {
    let result: Result<(), String> = Ok(());
    urace_executor::seccomp::assert_sandbox_active(result, false)
        .expect("non-Linux path should always pass");
}
