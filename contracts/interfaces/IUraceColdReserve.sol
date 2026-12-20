// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

/// @title IUraceColdReserve
/// @notice Immutable cold-reserve escrow holding ≥80% of USDC backing outstanding UCR.
/// @dev Principal flow (deposit/schedule/execute/cancel) is non-upgradable.
///      Only the view periphery (UraceColdReserveViewProxy) is upgradable.
interface IUraceColdReserve {
    // ── Events ──────────────────────────────────────────────────────────────────
    event Deposited(address indexed depositor, uint256 amount);
    event ReleaseScheduled(uint256 indexed scheduleId, uint256 amount, uint256 activationTimestamp);
    event ReleaseExecuted(uint256 indexed scheduleId, uint256 amount);
    event ReleaseCancelled(uint256 indexed scheduleId);
    event EmergencyTopUp(uint256 amount, uint256 timestamp);
    event Paused(address indexed by);
    event Unpaused(address indexed by);

    // ── Principal flow (immutable) ───────────────────────────────────────────────
    function deposit(uint256 amount) external;
    function scheduleReleaseToHot(uint256 amount, uint256 activationTimestamp) external;
    function executeScheduledRelease(uint256 scheduleId) external;
    function cancelScheduledRelease(uint256 scheduleId) external;
    function emergencyTopUpHot(uint256 amount) external;
    function pause() external;
    function unpause() external;

    // ── Views ────────────────────────────────────────────────────────────────────
    function balance() external view returns (uint256);
    function outstandingUcrEquivalent() external view returns (uint256);
    function isPaused() external view returns (bool);
    function hotMultisig() external view returns (address);
    function usdcToken() external view returns (address);
    function minTimelock() external view returns (uint256);
    function scheduledRelease(uint256 scheduleId) external view returns (uint256 amount, uint256 activationTimestamp, bool executed);
}
