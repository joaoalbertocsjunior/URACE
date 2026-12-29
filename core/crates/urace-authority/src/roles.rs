//! Compile-time reserved-role separation.
//!
//! Each reserved principal (AUTO_PROPOSER, OPERATOR, SIGNER) is a marker type
//! with an associated `ALLOWED_OPS` list. The `*_op!` macros const-assert
//! that a literal op belongs to the role's allow-list, so a `Signer` op
//! can never be routed through an `Operator` call path — the compiler
//! rejects it before any runtime check runs.

use crate::pdp::{
    AuthorizationRequest, OPERATOR_ALLOWED_OPS, OPERATOR_ID, SIGNER_ALLOWED_OPS, SIGNER_ID,
};
use urace_schema::AUTO_PROPOSER_ID;

pub const AUTO_PROPOSER_ALLOWED_OPS: &[&str] = &[
    "governance.emergency.FreezeMinting",
    "governance.emergency.HaltProtocol",
];

mod sealed {
    pub trait Sealed {}
}

/// Marker trait implemented by each reserved principal type.
pub trait ReservedRole: sealed::Sealed {
    const ID: &'static str;
    const ALLOWED_OPS: &'static [&'static str];

    fn is_allowed_runtime(op: &str) -> bool {
        Self::ALLOWED_OPS.iter().any(|allowed| *allowed == op)
    }
}

/// Reserved principal for automatic treasury-breaker proposals.
pub struct AutoProposer;
/// Reserved principal for human operators handling emergency ops.
pub struct Operator;
/// Reserved principal for hot-multisig signer-set governance.
pub struct Signer;

impl sealed::Sealed for AutoProposer {}
impl sealed::Sealed for Operator {}
impl sealed::Sealed for Signer {}

impl AutoProposer {
    pub const ID: &'static str = AUTO_PROPOSER_ID;
    pub const ALLOWED_OPS: &'static [&'static str] = AUTO_PROPOSER_ALLOWED_OPS;
}
impl Operator {
    pub const ID: &'static str = OPERATOR_ID;
    pub const ALLOWED_OPS: &'static [&'static str] = OPERATOR_ALLOWED_OPS;
}
impl Signer {
    pub const ID: &'static str = SIGNER_ID;
    pub const ALLOWED_OPS: &'static [&'static str] = SIGNER_ALLOWED_OPS;
}

impl ReservedRole for AutoProposer {
    const ID: &'static str = AUTO_PROPOSER_ID;
    const ALLOWED_OPS: &'static [&'static str] = AUTO_PROPOSER_ALLOWED_OPS;
}
impl ReservedRole for Operator {
    const ID: &'static str = OPERATOR_ID;
    const ALLOWED_OPS: &'static [&'static str] = OPERATOR_ALLOWED_OPS;
}
impl ReservedRole for Signer {
    const ID: &'static str = SIGNER_ID;
    const ALLOWED_OPS: &'static [&'static str] = SIGNER_ALLOWED_OPS;
}

/// Const helper used by the `*_op!` macros to assert a literal op is in a
/// role's allow-list. Emits a compile-time panic otherwise.
pub const fn assert_op_in_list(op: &str, list: &[&str]) {
    let bytes = op.as_bytes();
    let mut i = 0;
    while i < list.len() {
        if const_eq(list[i].as_bytes(), bytes) {
            return;
        }
        i += 1;
    }
    panic!("op literal is not in this role's allow-list");
}

const fn const_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// Compile-time check: the literal op must be in `AutoProposer::ALLOWED_OPS`.
#[macro_export]
macro_rules! auto_proposer_op {
    ($op:literal) => {{
        const _: () =
            $crate::roles::assert_op_in_list($op, $crate::roles::AutoProposer::ALLOWED_OPS);
        $op
    }};
}

/// Compile-time check: the literal op must be in `Operator::ALLOWED_OPS`.
#[macro_export]
macro_rules! operator_op {
    ($op:literal) => {{
        const _: () = $crate::roles::assert_op_in_list($op, $crate::roles::Operator::ALLOWED_OPS);
        $op
    }};
}

/// Compile-time check: the literal op must be in `Signer::ALLOWED_OPS`.
#[macro_export]
macro_rules! signer_op {
    ($op:literal) => {{
        const _: () = $crate::roles::assert_op_in_list($op, $crate::roles::Signer::ALLOWED_OPS);
        $op
    }};
}

/// Shared gate used by the PDP: deny when the principal matches a reserved
/// role's ID but the op is not in that role's allow-list.
pub fn enforce_reserved_role_gate(req: &AuthorizationRequest) -> Result<(), String> {
    check_role::<AutoProposer>(req, "AUTO_PROPOSER_ID")?;
    check_role::<Operator>(req, "OPERATOR_ID")?;
    check_role::<Signer>(req, "SIGNER_ID")?;
    Ok(())
}

fn check_role<R: ReservedRole>(req: &AuthorizationRequest, label: &str) -> Result<(), String> {
    if req.principal_id.0 == R::ID && !R::is_allowed_runtime(&req.operation.0) {
        return Err(format!(
            "{label} may only submit {:?}; got {:?}",
            R::ALLOWED_OPS,
            req.operation.0
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_proposer_allow_list_matches() {
        assert!(AutoProposer::is_allowed_runtime(
            "governance.emergency.FreezeMinting"
        ));
        assert!(AutoProposer::is_allowed_runtime(
            "governance.emergency.HaltProtocol"
        ));
        assert!(!AutoProposer::is_allowed_runtime(
            "governance.emergency.CustodyMigration"
        ));
    }

    #[test]
    fn cross_role_denials() {
        assert!(!Operator::is_allowed_runtime(
            "governance.signer_set.AddSigner"
        ));
        assert!(!Signer::is_allowed_runtime(
            "governance.emergency.CustodyMigration"
        ));
        assert!(!AutoProposer::is_allowed_runtime(
            "governance.emergency.CustodyMigration"
        ));
    }

    #[test]
    fn macro_accepts_allowed_literals() {
        let a = auto_proposer_op!("governance.emergency.FreezeMinting");
        let o = operator_op!("governance.emergency.CustodyMigration");
        let s = signer_op!("governance.signer_set.AddSigner");
        assert_eq!(a, "governance.emergency.FreezeMinting");
        assert_eq!(o, "governance.emergency.CustodyMigration");
        assert_eq!(s, "governance.signer_set.AddSigner");
    }
}
