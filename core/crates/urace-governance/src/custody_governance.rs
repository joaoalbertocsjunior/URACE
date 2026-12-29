//! Custody signer-set governance — hot-multisig signer management.
//!
//! Signer additions, removals, rotations, and threshold changes are governance
//! proposals with `peg_change_timelock_epochs` delay (reuses peg governance timelock).
//! Threshold invariant: `1 <= threshold <= signer_count` after every change.

use crate::peg_governance::PegTimelockError;

/// A proposal to change the hot-multisig signer set.
#[derive(Debug, Clone)]
pub struct SignerSetChangeProposal {
    pub proposal_id: String,
    pub action: SignerSetAction,
    /// Epoch at which the proposal activates if it passes.
    pub activation_epoch: u64,
    pub proposed_at_epoch: u64,
}

/// The specific change to the signer set.
#[derive(Debug, Clone)]
pub enum SignerSetAction {
    AddSigner {
        peer_id: String,
        evm_address: String,
    },
    RemoveSigner {
        peer_id: String,
    },
    RotateSigner {
        from_peer_id: String,
        to_peer_id: String,
        to_evm_address: String,
    },
    /// Change the threshold. Must satisfy 1 <= new_threshold <= signer_count after the change.
    ChangeThreshold {
        new_threshold: usize,
    },
}

impl SignerSetAction {
    /// Operation descriptor used by the PDP (`governance.signer_set.<Variant>`).
    pub fn pdp_operation(&self) -> &'static str {
        match self {
            SignerSetAction::AddSigner { .. } => "governance.signer_set.AddSigner",
            SignerSetAction::RemoveSigner { .. } => "governance.signer_set.RemoveSigner",
            SignerSetAction::RotateSigner { .. } => "governance.signer_set.RotateSigner",
            SignerSetAction::ChangeThreshold { .. } => "governance.signer_set.ChangeThreshold",
        }
    }
}

/// A single signer in the hot multisig.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustodySigner {
    pub peer_id: String,
    pub evm_address: String,
    pub added_at_epoch: u64,
}

/// The current hot-multisig signer set with threshold.
#[derive(Debug, Clone)]
pub struct CustodySignerSet {
    signers: Vec<CustodySigner>,
    threshold: usize,
}

#[derive(Debug, PartialEq)]
pub enum CustodyGovernanceError {
    TimelockNotMet(PegTimelockError),
    DuplicateSigner {
        peer_id: String,
    },
    SignerNotFound {
        peer_id: String,
    },
    WouldDropBelowThreshold {
        current: usize,
        threshold: usize,
    },
    InvalidThreshold {
        requested: usize,
        signer_count: usize,
    },
    EmptySignerSet,
}

impl std::fmt::Display for CustodyGovernanceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TimelockNotMet(e) => write!(f, "timelock not met: {e}"),
            Self::DuplicateSigner { peer_id } => write!(f, "signer already exists: {peer_id}"),
            Self::SignerNotFound { peer_id } => write!(f, "signer not found: {peer_id}"),
            Self::WouldDropBelowThreshold { current, threshold } => write!(
                f,
                "removing signer would drop count to {} which is below threshold {}",
                current - 1, threshold
            ),
            Self::InvalidThreshold { requested, signer_count } => write!(
                f,
                "threshold {requested} invalid for signer count {signer_count}: must be 1..={signer_count}"
            ),
            Self::EmptySignerSet => write!(f, "signer set must have at least one member"),
        }
    }
}

impl std::error::Error for CustodyGovernanceError {}

impl CustodySignerSet {
    /// Create a new signer set. Panics if initial list is empty or threshold is invalid.
    pub fn new(initial: Vec<CustodySigner>, threshold: usize) -> Self {
        assert!(
            !initial.is_empty(),
            "signer set must have at least one signer"
        );
        assert!(
            threshold >= 1 && threshold <= initial.len(),
            "threshold {threshold} out of range [1, {}]",
            initial.len()
        );
        Self {
            signers: initial,
            threshold,
        }
    }

    /// Apply a signer-set change action at the given epoch.
    pub fn apply(
        &mut self,
        action: &SignerSetAction,
        current_epoch: u64,
    ) -> Result<(), CustodyGovernanceError> {
        match action {
            SignerSetAction::AddSigner {
                peer_id,
                evm_address,
            } => {
                if self.signers.iter().any(|s| s.peer_id == *peer_id) {
                    return Err(CustodyGovernanceError::DuplicateSigner {
                        peer_id: peer_id.clone(),
                    });
                }
                self.signers.push(CustodySigner {
                    peer_id: peer_id.clone(),
                    evm_address: evm_address.clone(),
                    added_at_epoch: current_epoch,
                });
                Ok(())
            }

            SignerSetAction::RemoveSigner { peer_id } => {
                let idx = self
                    .signers
                    .iter()
                    .position(|s| s.peer_id == *peer_id)
                    .ok_or_else(|| CustodyGovernanceError::SignerNotFound {
                        peer_id: peer_id.clone(),
                    })?;
                if self.signers.len() <= self.threshold {
                    return Err(CustodyGovernanceError::WouldDropBelowThreshold {
                        current: self.signers.len(),
                        threshold: self.threshold,
                    });
                }
                self.signers.remove(idx);
                Ok(())
            }

            SignerSetAction::RotateSigner {
                from_peer_id,
                to_peer_id,
                to_evm_address,
            } => {
                // Check destination doesn't already exist (unless same peer rotating address).
                if from_peer_id != to_peer_id
                    && self.signers.iter().any(|s| s.peer_id == *to_peer_id)
                {
                    return Err(CustodyGovernanceError::DuplicateSigner {
                        peer_id: to_peer_id.clone(),
                    });
                }
                let signer = self
                    .signers
                    .iter_mut()
                    .find(|s| s.peer_id == *from_peer_id)
                    .ok_or_else(|| CustodyGovernanceError::SignerNotFound {
                        peer_id: from_peer_id.clone(),
                    })?;
                signer.peer_id = to_peer_id.clone();
                signer.evm_address = to_evm_address.clone();
                signer.added_at_epoch = current_epoch;
                Ok(())
            }

            SignerSetAction::ChangeThreshold { new_threshold } => {
                if *new_threshold == 0 || *new_threshold > self.signers.len() {
                    return Err(CustodyGovernanceError::InvalidThreshold {
                        requested: *new_threshold,
                        signer_count: self.signers.len(),
                    });
                }
                self.threshold = *new_threshold;
                Ok(())
            }
        }
    }

    pub fn signer_count(&self) -> usize {
        self.signers.len()
    }
    pub fn threshold(&self) -> usize {
        self.threshold
    }
    pub fn signer_addresses(&self) -> Vec<String> {
        self.signers.iter().map(|s| s.evm_address.clone()).collect()
    }
    pub fn signers(&self) -> &[CustodySigner] {
        &self.signers
    }
}

/// Validate that a signer-set change proposal respects the governance timelock.
/// Reuses the same `peg_change_timelock_epochs` as peg governance.
pub fn check_signer_set_timelock(
    proposal: &SignerSetChangeProposal,
    current_epoch: u64,
    timelock_epochs: u64,
) -> Result<(), CustodyGovernanceError> {
    let earliest = current_epoch.saturating_add(timelock_epochs);
    if proposal.activation_epoch < earliest {
        return Err(CustodyGovernanceError::TimelockNotMet(
            PegTimelockError::TimelockNotMet {
                activation_epoch: proposal.activation_epoch,
                current_epoch,
                timelock_epochs,
                earliest,
            },
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_set() -> CustodySignerSet {
        CustodySignerSet::new(
            vec![
                CustodySigner {
                    peer_id: "p1".into(),
                    evm_address: "0xA1".into(),
                    added_at_epoch: 0,
                },
                CustodySigner {
                    peer_id: "p2".into(),
                    evm_address: "0xA2".into(),
                    added_at_epoch: 0,
                },
                CustodySigner {
                    peer_id: "p3".into(),
                    evm_address: "0xA3".into(),
                    added_at_epoch: 0,
                },
                CustodySigner {
                    peer_id: "p4".into(),
                    evm_address: "0xA4".into(),
                    added_at_epoch: 0,
                },
                CustodySigner {
                    peer_id: "p5".into(),
                    evm_address: "0xA5".into(),
                    added_at_epoch: 0,
                },
            ],
            3,
        )
    }

    fn proposal_at(epoch: u64) -> SignerSetChangeProposal {
        SignerSetChangeProposal {
            proposal_id: "prop-1".into(),
            action: SignerSetAction::AddSigner {
                peer_id: "new".into(),
                evm_address: "0xNew".into(),
            },
            activation_epoch: epoch,
            proposed_at_epoch: 0,
        }
    }

    #[test]
    fn add_signer_timelock_met_succeeds() {
        let mut set = default_set();
        let p = proposal_at(172);
        assert!(check_signer_set_timelock(&p, 100, 72).is_ok());
        set.apply(&p.action, 172).unwrap();
        assert_eq!(set.signer_count(), 6);
    }

    #[test]
    fn add_signer_timelock_not_met_fails() {
        let p = proposal_at(150); // 150 < 100 + 72 = 172
        assert!(check_signer_set_timelock(&p, 100, 72).is_err());
    }

    #[test]
    fn timelock_zero_means_immediate() {
        let p = proposal_at(100);
        assert!(check_signer_set_timelock(&p, 100, 0).is_ok());
    }

    #[test]
    fn remove_signer_that_would_drop_below_threshold_fails() {
        let mut set = CustodySignerSet::new(
            vec![
                CustodySigner {
                    peer_id: "p1".into(),
                    evm_address: "0xA1".into(),
                    added_at_epoch: 0,
                },
                CustodySigner {
                    peer_id: "p2".into(),
                    evm_address: "0xA2".into(),
                    added_at_epoch: 0,
                },
                CustodySigner {
                    peer_id: "p3".into(),
                    evm_address: "0xA3".into(),
                    added_at_epoch: 0,
                },
            ],
            3, // threshold == count; removing any signer would drop below
        );
        let action = SignerSetAction::RemoveSigner {
            peer_id: "p1".into(),
        };
        let err = set.apply(&action, 200).unwrap_err();
        assert!(matches!(
            err,
            CustodyGovernanceError::WouldDropBelowThreshold { .. }
        ));
    }

    #[test]
    fn remove_signer_above_threshold_succeeds() {
        let mut set = default_set(); // 5 signers, threshold 3; removing 1 leaves 4 >= 3
        let action = SignerSetAction::RemoveSigner {
            peer_id: "p5".into(),
        };
        set.apply(&action, 200).unwrap();
        assert_eq!(set.signer_count(), 4);
    }

    #[test]
    fn add_duplicate_signer_fails() {
        let mut set = default_set();
        let action = SignerSetAction::AddSigner {
            peer_id: "p1".into(),
            evm_address: "0xNew".into(),
        };
        let err = set.apply(&action, 200).unwrap_err();
        assert!(matches!(
            err,
            CustodyGovernanceError::DuplicateSigner { .. }
        ));
    }

    #[test]
    fn change_threshold_to_zero_fails() {
        let mut set = default_set();
        let action = SignerSetAction::ChangeThreshold { new_threshold: 0 };
        assert!(set.apply(&action, 200).is_err());
    }

    #[test]
    fn change_threshold_above_signer_count_fails() {
        let mut set = default_set(); // 5 signers
        let action = SignerSetAction::ChangeThreshold { new_threshold: 6 };
        let err = set.apply(&action, 200).unwrap_err();
        assert!(matches!(
            err,
            CustodyGovernanceError::InvalidThreshold {
                requested: 6,
                signer_count: 5
            }
        ));
    }

    #[test]
    fn change_threshold_valid_range_succeeds() {
        let mut set = default_set();
        set.apply(&SignerSetAction::ChangeThreshold { new_threshold: 4 }, 200)
            .unwrap();
        assert_eq!(set.threshold(), 4);
    }

    #[test]
    fn rotate_signer_preserves_count_and_threshold() {
        let mut set = default_set();
        let action = SignerSetAction::RotateSigner {
            from_peer_id: "p3".into(),
            to_peer_id: "p3-new".into(),
            to_evm_address: "0xNew3".into(),
        };
        set.apply(&action, 200).unwrap();
        assert_eq!(set.signer_count(), 5); // count unchanged
        assert_eq!(set.threshold(), 3); // threshold unchanged
                                        // Old peer gone, new peer present
        assert!(!set.signers().iter().any(|s| s.peer_id == "p3"));
        assert!(set.signers().iter().any(|s| s.peer_id == "p3-new"));
    }

    #[test]
    fn rotate_to_existing_peer_id_fails() {
        let mut set = default_set();
        let action = SignerSetAction::RotateSigner {
            from_peer_id: "p1".into(),
            to_peer_id: "p2".into(), // already exists
            to_evm_address: "0xNew".into(),
        };
        assert!(matches!(
            set.apply(&action, 200),
            Err(CustodyGovernanceError::DuplicateSigner { .. })
        ));
    }

    #[test]
    fn remove_nonexistent_signer_fails() {
        let mut set = default_set();
        let action = SignerSetAction::RemoveSigner {
            peer_id: "ghost".into(),
        };
        assert!(matches!(
            set.apply(&action, 200),
            Err(CustodyGovernanceError::SignerNotFound { .. })
        ));
    }

    #[test]
    fn signer_addresses_returns_all_evm_addresses() {
        let set = default_set();
        let addrs = set.signer_addresses();
        assert_eq!(addrs.len(), 5);
        assert!(addrs.contains(&"0xA1".to_string()));
    }

    #[test]
    fn pdp_operation_strings_cover_all_variants() {
        assert_eq!(
            SignerSetAction::AddSigner {
                peer_id: "p".into(),
                evm_address: "0x".into()
            }
            .pdp_operation(),
            "governance.signer_set.AddSigner"
        );
        assert_eq!(
            SignerSetAction::RemoveSigner {
                peer_id: "p".into()
            }
            .pdp_operation(),
            "governance.signer_set.RemoveSigner"
        );
        assert_eq!(
            SignerSetAction::RotateSigner {
                from_peer_id: "a".into(),
                to_peer_id: "b".into(),
                to_evm_address: "0x".into(),
            }
            .pdp_operation(),
            "governance.signer_set.RotateSigner"
        );
        assert_eq!(
            SignerSetAction::ChangeThreshold { new_threshold: 2 }.pdp_operation(),
            "governance.signer_set.ChangeThreshold"
        );
    }
}
