// SPDX-License-Identifier: Apache-2.0
pragma solidity ^0.8.24;

interface IUraceColdReserve {
    // ── Events ────────────────────────────────────────────────────────────────
    event Deposited(address indexed from, uint256 amount);
    event DepositedWithToken(address indexed depositor, address indexed token, uint256 amount);
    event ReleaseScheduled(uint256 indexed scheduleId, uint256 amount, uint256 activationTimestamp);
    event ReleaseExecuted(uint256 indexed scheduleId, uint256 amount);
    event ReleaseCancelled(uint256 indexed scheduleId);
    event Paused(address by);
    event Unpaused(address by);

    // ── Principal flow (immutable) ─────────────────────────────────────────────
    function deposit(uint256 amount) external;
    function scheduleReleaseToHot(uint256 amount, uint256 activationTimestamp) external;
    function executeScheduledRelease(uint256 scheduleId) external;
    function cancelScheduledRelease(uint256 scheduleId) external;
    function emergencyTopUpHot(uint256 amount) external;
    function pause() external;
    function unpause() external;

    // ── Views ─────────────────────────────────────────────────────────────────
    function balance() external view returns (uint256);
    function outstandingUcrEquivalent() external view returns (uint256);
    function isPaused() external view returns (bool);
    function hotMultisig() external view returns (address);
    function usdcToken() external view returns (address);
    function minTimelock() external view returns (uint256);
}
