//! Runtime broadcast events — emitted by the loop for in-process subscribers.
//!
//! The TUI and any other live consumers subscribe via
//! `LoopContext::event_bcast.subscribe()`.  The channel is lossy (broadcast
//! drops slow receivers) so subscribers should not rely on receiving every event.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum RuntimeEvent {
    /// Emitted at the end of every cycle with a snapshot of key counters.
    CycleCompleted {
        cycle: u64,
        work_queue_len: usize,
        credit_balance_ucr: i64,
        last_cycle_at: String,
    },
    /// Emitted when UCR is credited to the daemon after a mint signal.
    CreditMinted {
        goal_id: String,
        amount_ucr: i64,
    },
}
