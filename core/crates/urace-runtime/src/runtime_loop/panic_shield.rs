//! Wraps an async future in `catch_unwind` so a panic in a tick does not
//! corrupt the HMAC-chained audit log. Too many consecutive panics triggers
//! supervised shutdown.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

pub struct PanicShield {
    pub max_consecutive_panics: u32,
    pub consecutive: Arc<AtomicU32>,
}

#[derive(Debug, thiserror::Error)]
pub enum ShieldError {
    #[error("inner task error: {0}")]
    Inner(#[from] anyhow::Error),
    #[error("task panicked (consecutive count = {0})")]
    Panicked(u32),
    #[error("too many consecutive panics; shutting down")]
    TooManyPanics,
}

impl PanicShield {
    pub fn new(max_consecutive_panics: u32) -> Self {
        Self {
            max_consecutive_panics,
            consecutive: Arc::new(AtomicU32::new(0)),
        }
    }

    /// Run `f` catching panics. Resets consecutive counter on success;
    /// increments on panic. Returns `Err(TooManyPanics)` once limit exceeded.
    pub async fn run<F, T, E>(&self, f: F) -> Result<T, ShieldError>
    where
        F: std::future::Future<Output = Result<T, E>> + Send,
        E: Into<anyhow::Error>,
        T: Send,
    {
        use futures::FutureExt;
        let result = std::panic::AssertUnwindSafe(f).catch_unwind().await;
        match result {
            Ok(Ok(v)) => {
                self.consecutive.store(0, Ordering::Relaxed);
                Ok(v)
            }
            Ok(Err(e)) => {
                self.consecutive.store(0, Ordering::Relaxed);
                Err(ShieldError::Inner(e.into()))
            }
            Err(_panic) => {
                let n = self.consecutive.fetch_add(1, Ordering::SeqCst) + 1;
                if n >= self.max_consecutive_panics {
                    return Err(ShieldError::TooManyPanics);
                }
                Err(ShieldError::Panicked(n))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn shield_catches_panic_and_increments_counter() {
        let s = PanicShield::new(5);
        let fut = async {
            panic!("test panic");
            #[allow(unreachable_code)]
            Ok::<(), anyhow::Error>(())
        };
        let r: Result<(), ShieldError> = s.run(fut).await;
        assert!(matches!(r, Err(ShieldError::Panicked(1))));
    }

    #[tokio::test]
    async fn shield_resets_counter_on_success() {
        let s = PanicShield::new(5);
        // Simulate a panic to increment the counter.
        let fut = async {
            panic!("oops");
            #[allow(unreachable_code)]
            Ok::<(), anyhow::Error>(())
        };
        let _ = s.run(fut).await;
        // Then a successful run should reset the counter.
        let r: Result<i32, ShieldError> = s
            .run(async { Ok::<i32, anyhow::Error>(42) })
            .await;
        assert!(r.is_ok());
        assert_eq!(s.consecutive.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn shield_errors_after_max_consecutive_panics() {
        let s = PanicShield::new(2);
        // First panic — counter becomes 1, limit is 2 so not yet TooMany.
        let fut1 = async {
            panic!("x");
            #[allow(unreachable_code)]
            Ok::<(), anyhow::Error>(())
        };
        let r1: Result<(), ShieldError> = s.run(fut1).await;
        assert!(matches!(r1, Err(ShieldError::Panicked(1))));
        // Second panic — counter becomes 2, equals limit → TooManyPanics.
        let fut2 = async {
            panic!("x");
            #[allow(unreachable_code)]
            Ok::<(), anyhow::Error>(())
        };
        let r2: Result<(), ShieldError> = s.run(fut2).await;
        assert!(matches!(r2, Err(ShieldError::TooManyPanics)));
    }

    #[tokio::test]
    async fn shield_passes_through_success() {
        let s = PanicShield::new(3);
        let r: Result<u32, ShieldError> = s
            .run(async { Ok::<u32, anyhow::Error>(99) })
            .await;
        assert_eq!(r.unwrap(), 99);
        assert_eq!(s.consecutive.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn shield_passes_through_inner_error() {
        let s = PanicShield::new(3);
        let r: Result<(), ShieldError> = s
            .run(async { Err::<(), anyhow::Error>(anyhow::anyhow!("inner error")) })
            .await;
        assert!(matches!(r, Err(ShieldError::Inner(_))));
        // Inner errors reset the panic counter (not a panic).
        assert_eq!(s.consecutive.load(Ordering::Relaxed), 0);
    }
}
