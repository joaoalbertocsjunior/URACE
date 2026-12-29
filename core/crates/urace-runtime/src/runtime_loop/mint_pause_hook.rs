//! Shared `mint_frozen` flag bridged into `EmergencyDispatcher` via `TreasuryPauseHook`.
//!
//! The dispatcher owns the hook; mint call-sites consult the same `AtomicBool`
//! directly so they can short-circuit without holding the dispatcher mutex.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use urace_governance::emergency_dispatch::{PauseError, TreasuryPauseHook};

/// `TreasuryPauseHook` whose state lives in an `AtomicBool` shared with the runtime loop.
#[derive(Clone)]
pub struct AtomicMintPauseHook {
    mint_frozen: Arc<AtomicBool>,
}

impl AtomicMintPauseHook {
    pub fn new(mint_frozen: Arc<AtomicBool>) -> Self {
        Self { mint_frozen }
    }
    pub fn flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.mint_frozen)
    }
}

impl TreasuryPauseHook for AtomicMintPauseHook {
    fn pause(&mut self) -> Result<(), PauseError> {
        if self.mint_frozen.swap(true, Ordering::AcqRel) {
            return Err(PauseError::AlreadyPaused);
        }
        Ok(())
    }
    fn unpause(&mut self) -> Result<(), PauseError> {
        if !self.mint_frozen.swap(false, Ordering::AcqRel) {
            return Err(PauseError::NotPaused);
        }
        Ok(())
    }
    fn is_paused(&self) -> bool {
        self.mint_frozen.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_sets_flag_and_second_call_errors() {
        let flag = Arc::new(AtomicBool::new(false));
        let mut hook = AtomicMintPauseHook::new(Arc::clone(&flag));
        hook.pause().unwrap();
        assert!(flag.load(Ordering::Acquire));
        assert_eq!(hook.pause(), Err(PauseError::AlreadyPaused));
    }

    #[test]
    fn unpause_clears_flag_and_second_call_errors() {
        let flag = Arc::new(AtomicBool::new(true));
        let mut hook = AtomicMintPauseHook::new(Arc::clone(&flag));
        hook.unpause().unwrap();
        assert!(!flag.load(Ordering::Acquire));
        assert_eq!(hook.unpause(), Err(PauseError::NotPaused));
    }
}
