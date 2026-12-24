// SPDX-License-Identifier: Apache-2.0
pragma solidity ^0.8.24;

import "./interfaces/IUraceColdReserve.sol";

/// @title UraceColdReserveViewProxy
/// @notice Upgradable periphery for read-only views and event forwarders.
///         The principal flow (deposit, scheduleReleaseToHot, executeScheduledRelease)
///         is on UraceColdReserve directly. Only view functionality is proxied here.
contract UraceColdReserveViewProxy {
    address public implementation;
    address public admin;

    constructor(address _impl, address _admin) {
        require(_impl != address(0), "zero impl");
        require(_admin != address(0), "zero admin");
        implementation = _impl;
        admin = _admin;
    }

    function upgrade(address newImpl) external {
        require(msg.sender == admin, "not admin");
        require(newImpl != address(0), "zero impl");
        implementation = newImpl;
    }

    function balance() external view returns (uint256) {
        return IUraceColdReserve(implementation).balance();
    }

    function isPaused() external view returns (bool) {
        return IUraceColdReserve(implementation).isPaused();
    }

    function outstandingUcrEquivalent() external view returns (uint256) {
        return IUraceColdReserve(implementation).outstandingUcrEquivalent();
    }
}
