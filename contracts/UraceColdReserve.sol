// SPDX-License-Identifier: Apache-2.0
pragma solidity ^0.8.24;

import "./interfaces/IUraceColdReserve.sol";

/// @title UraceColdReserve
/// @notice Immutable cold escrow holding ≥80% of USDC backing outstanding UCR.
///         Principal flow (deposit, scheduleReleaseToHot, executeScheduledRelease) is
///         non-upgradable. Only view periphery is upgradable via UraceColdReserveViewProxy.
///         USDC is the sole accepted asset — address fixed at deployment.
contract UraceColdReserve is IUraceColdReserve {
    // ── Immutable config ───────────────────────────────────────────────────────
    address public immutable override usdcToken;
    address public immutable override hotMultisig;
    address public immutable governance;
    uint256 public immutable override minTimelock;

    // ── State ──────────────────────────────────────────────────────────────────
    bool private _paused;
    uint256 private _scheduleCounter;
    uint256 private _lastEmergencyTopUp;

    struct Schedule {
        uint256 amount;
        uint256 activationTimestamp;
        bool executed;
        bool cancelled;
    }
    mapping(uint256 => Schedule) private _schedules;

    // ── Constructor ────────────────────────────────────────────────────────────
    constructor(
        address _usdcToken,
        address _hotMultisig,
        address _governance,
        uint256 _minTimelock
    ) {
        require(_usdcToken != address(0), "zero usdc");
        require(_hotMultisig != address(0), "zero hot");
        require(_governance != address(0), "zero gov");
        require(_minTimelock >= 86400, "timelock too short");
        usdcToken  = _usdcToken;
        hotMultisig = _hotMultisig;
        governance = _governance;
        minTimelock = _minTimelock;
    }

    // ── Modifiers ──────────────────────────────────────────────────────────────
    modifier whenNotPaused() {
        require(!_paused, "paused");
        _;
    }
    modifier onlyHot() {
        require(msg.sender == hotMultisig, "not hot multisig");
        _;
    }
    modifier onlyGov() {
        require(msg.sender == governance, "not governance");
        _;
    }

    // ── Principal flow ─────────────────────────────────────────────────────────

    /// @notice Deposit USDC; caller must have approved this contract.
    function deposit(uint256 amount) external override whenNotPaused {
        require(amount > 0, "zero amount");
        _transferFrom(msg.sender, address(this), amount);
        emit Deposited(msg.sender, amount);
    }

    /// @notice Schedule a USDC release to the hot multisig.
    function scheduleReleaseToHot(uint256 amount, uint256 activationTimestamp)
        external override onlyHot whenNotPaused
    {
        require(amount > 0, "zero amount");
        require(activationTimestamp >= block.timestamp + minTimelock, "timelock not met");
        uint256 id = ++_scheduleCounter;
        _schedules[id] = Schedule(amount, activationTimestamp, false, false);
        emit ReleaseScheduled(id, amount, activationTimestamp);
    }

    /// @notice Execute a scheduled release after its activation timestamp.
    function executeScheduledRelease(uint256 scheduleId) external override whenNotPaused {
        Schedule storage s = _schedules[scheduleId];
        require(s.amount > 0, "no schedule");
        require(!s.executed, "already executed");
        require(!s.cancelled, "cancelled");
        require(block.timestamp >= s.activationTimestamp, "not yet active");
        s.executed = true;
        _transfer(hotMultisig, s.amount);
        emit ReleaseExecuted(scheduleId, s.amount);
    }

    /// @notice Cancel a scheduled release (hot multisig or governance only).
    function cancelScheduledRelease(uint256 scheduleId) external override {
        require(msg.sender == hotMultisig || msg.sender == governance, "not authorised");
        Schedule storage s = _schedules[scheduleId];
        require(s.amount > 0, "no schedule");
        require(!s.executed, "already executed");
        require(!s.cancelled, "already cancelled");
        s.cancelled = true;
        emit ReleaseCancelled(scheduleId);
    }

    /// @notice Emergency top-up: move USDC from cold to hot. Rate-limited to once per 7 days.
    function emergencyTopUpHot(uint256 amount) external override onlyHot whenNotPaused {
        require(block.timestamp >= _lastEmergencyTopUp + 7 days, "rate limited");
        require(amount > 0, "zero amount");
        _lastEmergencyTopUp = block.timestamp;
        _transfer(hotMultisig, amount);
    }

    function pause() external override onlyGov {
        require(!_paused, "already paused");
        _paused = true;
        emit Paused(msg.sender);
    }

    function unpause() external override onlyGov {
        require(_paused, "not paused");
        _paused = false;
        emit Unpaused(msg.sender);
    }

    // ── Views ──────────────────────────────────────────────────────────────────

    function balance() external view override returns (uint256) {
        return _balanceOf(address(this));
    }

    function outstandingUcrEquivalent() external view override returns (uint256) {
        // Stub: returns 0 until an oracle or on-chain UCR counter is wired.
        return 0;
    }

    function isPaused() external view override returns (bool) {
        return _paused;
    }

    // ── Internal ERC-20 helpers (avoid SafeERC20 dep for minimal contract) ─────

    function _transferFrom(address from, address to, uint256 amount) internal {
        (bool ok, bytes memory data) = usdcToken.call(
            abi.encodeWithSignature("transferFrom(address,address,uint256)", from, to, amount)
        );
        require(ok && (data.length == 0 || abi.decode(data, (bool))), "transferFrom failed");
    }

    function _transfer(address to, uint256 amount) internal {
        (bool ok, bytes memory data) = usdcToken.call(
            abi.encodeWithSignature("transfer(address,uint256)", to, amount)
        );
        require(ok && (data.length == 0 || abi.decode(data, (bool))), "transfer failed");
    }

    function _balanceOf(address account) internal view returns (uint256) {
        (bool ok, bytes memory data) = usdcToken.staticcall(
            abi.encodeWithSignature("balanceOf(address)", account)
        );
        require(ok, "balanceOf failed");
        return abi.decode(data, (uint256));
    }
}
