// SPDX-License-Identifier: Apache-2.0
pragma solidity ^0.8.24;

import "../UraceColdReserve.sol";
import "../UraceColdReserveViewProxy.sol";

contract DeployColdReserve {
    function run(
        address usdcToken,
        address hotMultisig,
        address governance
    ) external returns (address core, address proxy) {
        UraceColdReserve coldReserve = new UraceColdReserve(
            usdcToken,
            hotMultisig,
            governance,
            86400 // 24h timelock
        );
        UraceColdReserveViewProxy viewProxy = new UraceColdReserveViewProxy(
            address(coldReserve),
            governance
        );
        return (address(coldReserve), address(viewProxy));
    }
}
