//! `PurchaseRecord` — binds a buyer to an exchange envelope at a specific
//! `SizeClass` moment.
//!
//! Rule E of the six-integration rules: delivery and purchase records must
//! carry the envelope's class as of binding time. A purchase is anchored to
//! an `envelope_id` and the class recorded at that instant; later promotion
//! of the active mint class does NOT retroactively rewrite outstanding
//! purchases, and delivery is rejected if the delivered envelope's class
//! differs from the recorded class.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use urace_types::SizeClass;

/// Opaque purchase identifier. Caller-assigned; uniqueness is enforced by the
/// ledger wrapper, not by this record.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PurchaseId(pub String);

impl PurchaseId {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }
}

/// Immutable purchase record.
///
/// `size_class_at_purchase` is captured at record-creation time and is the
/// only class acceptable on delivery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurchaseRecord {
    purchase_id: PurchaseId,
    buyer: String,
    envelope_id: String,
    size_class_at_purchase: SizeClass,
    price_units: u64,
    recorded_at_ms: i64,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PurchaseError {
    #[error("purchase id is empty")]
    EmptyPurchaseId,
    #[error("buyer id is empty")]
    EmptyBuyer,
    #[error("envelope id is empty")]
    EmptyEnvelope,
    #[error(
        "delivered class {delivered:?} does not match purchase class {recorded:?} for {purchase_id}"
    )]
    ClassMismatch {
        purchase_id: String,
        delivered: SizeClass,
        recorded: SizeClass,
    },
}

impl PurchaseRecord {
    /// Construct a new purchase record. Caller must supply the envelope's
    /// `size_class` at the moment of purchase — not the registry's current
    /// active class, which may have advanced since the envelope was minted.
    pub fn new(
        purchase_id: PurchaseId,
        buyer: impl Into<String>,
        envelope_id: impl Into<String>,
        size_class_at_purchase: SizeClass,
        price_units: u64,
        recorded_at_ms: i64,
    ) -> Result<Self, PurchaseError> {
        let buyer: String = buyer.into();
        let envelope_id: String = envelope_id.into();
        if purchase_id.0.is_empty() {
            return Err(PurchaseError::EmptyPurchaseId);
        }
        if buyer.is_empty() {
            return Err(PurchaseError::EmptyBuyer);
        }
        if envelope_id.is_empty() {
            return Err(PurchaseError::EmptyEnvelope);
        }
        Ok(Self {
            purchase_id,
            buyer,
            envelope_id,
            size_class_at_purchase,
            price_units,
            recorded_at_ms,
        })
    }

    pub fn purchase_id(&self) -> &PurchaseId {
        &self.purchase_id
    }

    pub fn buyer(&self) -> &str {
        &self.buyer
    }

    pub fn envelope_id(&self) -> &str {
        &self.envelope_id
    }

    /// Immutable class captured at purchase time.
    pub fn size_class_at_purchase(&self) -> SizeClass {
        self.size_class_at_purchase
    }

    pub fn price_units(&self) -> u64 {
        self.price_units
    }

    pub fn recorded_at_ms(&self) -> i64 {
        self.recorded_at_ms
    }

    /// Delivery-match gate: accept delivery only if the delivered envelope's
    /// class equals the class recorded at purchase. Cross-class substitution
    /// is a protocol-level error, not a soft warning.
    pub fn check_delivery(&self, delivered_class: SizeClass) -> Result<(), PurchaseError> {
        if delivered_class == self.size_class_at_purchase {
            Ok(())
        } else {
            Err(PurchaseError::ClassMismatch {
                purchase_id: self.purchase_id.0.clone(),
                delivered: delivered_class,
                recorded: self.size_class_at_purchase,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> PurchaseRecord {
        PurchaseRecord::new(
            PurchaseId::new("p-1"),
            "buyer-A",
            "env-1",
            SizeClass::Medium,
            42,
            100,
        )
        .unwrap()
    }

    #[test]
    fn construct_round_trip() {
        let r = record();
        assert_eq!(r.size_class_at_purchase(), SizeClass::Medium);
        assert_eq!(r.price_units(), 42);
        assert_eq!(r.buyer(), "buyer-A");
    }

    #[test]
    fn empty_purchase_id_rejected() {
        let err = PurchaseRecord::new(
            PurchaseId::new(""),
            "b",
            "e",
            SizeClass::Micro,
            1,
            0,
        )
        .unwrap_err();
        assert_eq!(err, PurchaseError::EmptyPurchaseId);
    }

    #[test]
    fn empty_buyer_rejected() {
        let err = PurchaseRecord::new(
            PurchaseId::new("p"),
            "",
            "e",
            SizeClass::Micro,
            1,
            0,
        )
        .unwrap_err();
        assert_eq!(err, PurchaseError::EmptyBuyer);
    }

    #[test]
    fn empty_envelope_rejected() {
        let err = PurchaseRecord::new(
            PurchaseId::new("p"),
            "b",
            "",
            SizeClass::Micro,
            1,
            0,
        )
        .unwrap_err();
        assert_eq!(err, PurchaseError::EmptyEnvelope);
    }

    #[test]
    fn delivery_matches_recorded_class() {
        let r = record();
        assert!(r.check_delivery(SizeClass::Medium).is_ok());
    }

    #[test]
    fn delivery_rejects_cross_class_substitution() {
        let r = record();
        let err = r.check_delivery(SizeClass::Large).unwrap_err();
        match err {
            PurchaseError::ClassMismatch {
                purchase_id,
                delivered,
                recorded,
            } => {
                assert_eq!(purchase_id, "p-1");
                assert_eq!(delivered, SizeClass::Large);
                assert_eq!(recorded, SizeClass::Medium);
            }
            other => panic!("expected ClassMismatch, got {other:?}"),
        }
    }

    #[test]
    fn serde_round_trip_preserves_class() {
        let r = record();
        let s = serde_json::to_string(&r).unwrap();
        let back: PurchaseRecord = serde_json::from_str(&s).unwrap();
        assert_eq!(back, r);
        assert!(s.contains("\"medium\""));
    }

    #[test]
    fn promotion_does_not_rewrite_outstanding_purchase() {
        // Record locked at Small; registry later promoted active to Large.
        let r = PurchaseRecord::new(
            PurchaseId::new("p-lock"),
            "b",
            "env-lock",
            SizeClass::Small,
            10,
            0,
        )
        .unwrap();
        // Delivery of a "promoted" envelope is a mismatch, not a substitution.
        assert!(r.check_delivery(SizeClass::Large).is_err());
        // The class recorded on the purchase itself is untouched.
        assert_eq!(r.size_class_at_purchase(), SizeClass::Small);
    }
}
