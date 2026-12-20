// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {Test} from "forge-std/Test.sol";
import {UraceColdReserve} from "../src/UraceColdReserve.sol";
import {ERC20} from "@openzeppelin/contracts/token/ERC20/ERC20.sol";

/// @dev Minimal mock USDC for tests
contract MockUSDC is ERC20 {
    constructor() ERC20("USD Coin", "USDC") {}
    function mint(address to, uint256 amount) external { _mint(to, amount); }
}

contract UraceColdReserveTest is Test {
    MockUSDC usdc;
    UraceColdReserve cold;
    address hot = address(0x1);
    address gov = address(0x2);
    address depositor = address(0x3);

    function setUp() public {
        usdc = new MockUSDC();
        cold = new UraceColdReserve(address(usdc), hot, gov, 86400);
        usdc.mint(depositor, 1_000_000e6);
        usdc.mint(hot, 1_000_000e6);
    }

    // Test 1: deposit increases balance
    function test_DepositIncreasesBalance() public {
        vm.startPrank(depositor);
        usdc.approve(address(cold), 100e6);
        cold.deposit(100e6);
        vm.stopPrank();
        assertEq(cold.balance(), 100e6);
    }

    // Test 2: schedule with insufficient timelock reverts
    function test_ScheduleWithoutTimelock_Reverts() public {
        vm.startPrank(depositor);
        usdc.approve(address(cold), 100e6);
        cold.deposit(100e6);
        vm.stopPrank();

        vm.prank(hot);
        vm.expectRevert("UraceColdReserve: activation < minTimelock");
        cold.scheduleReleaseToHot(50e6, block.timestamp + 3600); // < 24h
    }

    // Test 3: execute before activation reverts
    function test_ExecuteBeforeActivation_Reverts() public {
        vm.startPrank(depositor);
        usdc.approve(address(cold), 100e6);
        cold.deposit(100e6);
        vm.stopPrank();

        uint256 activation = block.timestamp + 86400;
        vm.prank(hot);
        cold.scheduleReleaseToHot(50e6, activation);

        vm.expectRevert("not yet active");
        cold.executeScheduledRelease(1);
    }

    // Test 4: execute after activation transfers USDC
    function test_ExecuteAfterActivation_Transfers() public {
        vm.startPrank(depositor);
        usdc.approve(address(cold), 100e6);
        cold.deposit(100e6);
        vm.stopPrank();

        uint256 activation = block.timestamp + 86400;
        vm.prank(hot);
        cold.scheduleReleaseToHot(50e6, activation);

        vm.warp(activation + 1);
        cold.executeScheduledRelease(1);
        assertEq(cold.balance(), 50e6);
        assertEq(usdc.balanceOf(hot), 1_000_000e6 + 50e6);
    }

    // Test 5: cancel by non-hot reverts
    function test_CancelByNonHot_Reverts() public {
        vm.startPrank(depositor);
        usdc.approve(address(cold), 100e6);
        cold.deposit(100e6);
        vm.stopPrank();

        vm.prank(hot);
        cold.scheduleReleaseToHot(50e6, block.timestamp + 86400);

        vm.prank(address(0xDEAD));
        vm.expectRevert("UraceColdReserve: not hotMultisig or paused");
        cold.cancelScheduledRelease(1);
    }

    // Test 6: emergency top-up twice within 7 days reverts
    function test_EmergencyTopUpRateLimit() public {
        vm.startPrank(depositor);
        usdc.approve(address(cold), 200e6);
        cold.deposit(200e6);
        vm.stopPrank();

        vm.prank(hot);
        cold.emergencyTopUpHot(10e6);

        vm.prank(hot);
        vm.expectRevert("UraceColdReserve: emergency top-up rate limit");
        cold.emergencyTopUpHot(10e6);
    }

    // Test 7: pause blocks all state-changing calls
    function test_PauseBlocksDeposit() public {
        vm.prank(gov);
        cold.pause();
        assertTrue(cold.isPaused());

        vm.startPrank(depositor);
        usdc.approve(address(cold), 100e6);
        vm.expectRevert("UraceColdReserve: paused");
        cold.deposit(100e6);
        vm.stopPrank();
    }

    // Test 8: fuzz — random deposit/schedule amounts maintain balance invariant
    function testFuzz_BalanceInvariant(uint256 depositAmt, uint256 scheduleAmt) public {
        depositAmt = bound(depositAmt, 1e6, 100_000e6);
        scheduleAmt = bound(scheduleAmt, 1, depositAmt);

        usdc.mint(address(this), depositAmt);
        usdc.approve(address(cold), depositAmt);
        cold.deposit(depositAmt);

        uint256 activation = block.timestamp + 86400;
        vm.prank(hot);
        cold.scheduleReleaseToHot(scheduleAmt, activation);

        vm.warp(activation + 1);
        cold.executeScheduledRelease(1);

        assertEq(cold.balance(), depositAmt - scheduleAmt);
    }
}
