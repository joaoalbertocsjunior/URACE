// SPDX-License-Identifier: Apache-2.0
pragma solidity ^0.8.24;

import {IUraceColdReserve} from "../interfaces/IUraceColdReserve.sol";

/// @title UraceColdReserveViewProxy
/// @notice Upgradable periphery for view queries. Never holds funds.
/// @dev Uses a simple owner-controlled implementation pointer.
contract UraceColdReserveViewProxy {
    address public implementation;
    address public owner;

    constructor(address _implementation) {
        implementation = _implementation;
        owner = msg.sender;
    }

    function upgrade(address newImplementation) external {
        require(msg.sender == owner, "not owner");
        implementation = newImplementation;
    }

    function balance() external view returns (uint256) {
        return IUraceColdReserve(implementation).balance();
    }

    function outstandingUcrEquivalent() external view returns (uint256) {
        return IUraceColdReserve(implementation).outstandingUcrEquivalent();
    }

    function isPaused() external view returns (bool) {
        return IUraceColdReserve(implementation).isPaused();
    }
}
