// SPDX-License-Identifier: Apache-2.0
pragma solidity ^0.8.24;

import {IERC20} from "@openzeppelin/contracts/token/ERC20/IERC20.sol";
import {ReentrancyGuard} from "@openzeppelin/contracts/security/ReentrancyGuard.sol";
import {IUraceColdReserve} from "../interfaces/IUraceColdReserve.sol";

/// @title UraceColdReserve
/// @notice Immutable escrow holding ≥80% of USDC backing outstanding UCR.
/// @dev No upgradability for principal flow. USDC address is fixed at deployment.
contract UraceColdReserve is IUraceColdReserve, ReentrancyGuard {
    // ── Immutable state ──────────────────────────────────────────────────────────
    address public immutable override usdcToken;
    address public immutable override hotMultisig;
    uint256 public immutable override minTimelock; // seconds
    address public immutable governance;

    // ── Mutable state ────────────────────────────────────────────────────────────
    bool private _paused;
    uint256 private _outstandingUcrEquivalent;
    uint256 private _scheduleCounter;
    uint256 private _lastEmergencyTopUp;

    struct ReleaseSchedule {
        uint256 amount;
        uint256 activationTimestamp;
        bool executed;
    }
    mapping(uint256 => ReleaseSchedule) private _schedules;

    // ── Modifiers ────────────────────────────────────────────────────────────────
    modifier onlyHotMultisig() {
        require(msg.sender == hotMultisig, "UraceColdReserve: not hotMultisig");
        _;
    }
    modifier onlyGovernance() {
        require(msg.sender == governance, "UraceColdReserve: not governance");
        _;
    }
    modifier whenNotPaused() {
        require(!_paused, "UraceColdReserve: paused");
        _;
    }

    constructor(
        address usdc,
        address _hotMultisig,
        address _governance,
        uint256 _minTimelock
    ) {
        require(usdc != address(0), "zero usdc");
        require(_hotMultisig != address(0), "zero hotMultisig");
        require(_governance != address(0), "zero governance");
        usdcToken = usdc;
        hotMultisig = _hotMultisig;
        governance = _governance;
        minTimelock = _minTimelock == 0 ? 86400 : _minTimelock;
    }

    // ── Principal flow ────────────────────────────────────────────────────────────

    function deposit(uint256 amount) external override whenNotPaused nonReentrant {
        require(amount > 0, "zero amount");
        // M9: explicit success check — usdcToken is immutable so only USDC is ever pulled.
        require(IERC20(usdcToken).transferFrom(msg.sender, address(this), amount), "transferFrom failed");
        emit DepositedWithToken(msg.sender, usdcToken, amount);
        emit Deposited(msg.sender, amount); // keep legacy event
    }

    function scheduleReleaseToHot(uint256 amount, uint256 activationTimestamp)
        external override onlyHotMultisig whenNotPaused
    {
        require(amount > 0, "zero amount");
        require(
            activationTimestamp >= block.timestamp + minTimelock,
            "UraceColdReserve: activation < minTimelock"
        );
        require(amount <= IERC20(usdcToken).balanceOf(address(this)), "insufficient balance");

        uint256 scheduleId = ++_scheduleCounter;
        _schedules[scheduleId] = ReleaseSchedule(amount, activationTimestamp, false);
        emit ReleaseScheduled(scheduleId, amount, activationTimestamp);
    }

    function executeScheduledRelease(uint256 scheduleId)
        external override whenNotPaused nonReentrant
    {
        ReleaseSchedule storage s = _schedules[scheduleId];
        require(s.amount > 0, "schedule not found");
        require(!s.executed, "already executed");
        require(block.timestamp >= s.activationTimestamp, "not yet active");

        s.executed = true;
        IERC20(usdcToken).transfer(hotMultisig, s.amount);
        emit ReleaseExecuted(scheduleId, s.amount);
    }

    function cancelScheduledRelease(uint256 scheduleId) external override {
        require(
            msg.sender == hotMultisig || _paused,
            "UraceColdReserve: not hotMultisig or paused"
        );
        ReleaseSchedule storage s = _schedules[scheduleId];
        require(s.amount > 0, "schedule not found");
        require(!s.executed, "already executed");
        s.executed = true; // mark as cancelled (prevents execution)
        emit ReleaseCancelled(scheduleId);
    }

    function emergencyTopUpHot(uint256 amount)
        external override onlyHotMultisig whenNotPaused nonReentrant
    {
        require(amount > 0, "zero amount");
        require(
            block.timestamp >= _lastEmergencyTopUp + 7 days,
            "UraceColdReserve: emergency top-up rate limit"
        );
        _lastEmergencyTopUp = block.timestamp;
        IERC20(usdcToken).transfer(hotMultisig, amount);
        emit EmergencyTopUp(amount, block.timestamp);
    }

    function pause() external override onlyGovernance {
        require(!_paused, "already paused");
        _paused = true;
        emit Paused(msg.sender);
    }

    function unpause() external override onlyGovernance {
        require(_paused, "not paused");
        _paused = false;
        emit Unpaused(msg.sender);
    }

    // ── Views ─────────────────────────────────────────────────────────────────────

    function balance() external view override returns (uint256) {
        return IERC20(usdcToken).balanceOf(address(this));
    }

    function outstandingUcrEquivalent() external view override returns (uint256) {
        return _outstandingUcrEquivalent;
    }

    function isPaused() external view override returns (bool) {
        return _paused;
    }

    function scheduledRelease(uint256 scheduleId)
        external view override
        returns (uint256 amount, uint256 activationTimestamp, bool executed)
    {
        ReleaseSchedule storage s = _schedules[scheduleId];
        return (s.amount, s.activationTimestamp, s.executed);
    }

    // ── Outstanding UCR tracking (called by governance/oracle) ───────────────────

    function setOutstandingUcrEquivalent(uint256 amount) external onlyGovernance {
        _outstandingUcrEquivalent = amount;
    }
}
