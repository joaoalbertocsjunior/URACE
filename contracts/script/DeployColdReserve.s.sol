// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {Script} from "forge-std/Script.sol";
import {UraceColdReserve} from "../src/UraceColdReserve.sol";
import {UraceColdReserveViewProxy} from "../src/UraceColdReserveViewProxy.sol";

contract DeployColdReserve is Script {
    function run() external {
        address usdc       = vm.envAddress("USDC_ADDRESS");
        address hotMultisig = vm.envAddress("HOT_MULTISIG");
        address governance = vm.envAddress("GOVERNANCE");
        uint256 timelock   = vm.envOr("MIN_TIMELOCK", uint256(86400));

        vm.startBroadcast();
        UraceColdReserve cold = new UraceColdReserve(usdc, hotMultisig, governance, timelock);
        UraceColdReserveViewProxy proxy = new UraceColdReserveViewProxy(address(cold));
        vm.stopBroadcast();

        // solhint-disable-next-line no-console
        console2.log("UraceColdReserve:", address(cold));
        console2.log("UraceColdReserveViewProxy:", address(proxy));
    }
}
