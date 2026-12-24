// SPDX-License-Identifier: Apache-2.0
pragma solidity ^0.8.24;

// NOTE: Requires Foundry. Run with: forge test --fuzz-runs 10000
// These tests are NOT run by cargo test — they require `forge` from the Foundry toolchain.

import "../UraceColdReserve.sol";
import "../interfaces/IUraceColdReserve.sol";

/// @dev Minimal ERC-20 stub for testing.
contract MockUSDC {
    mapping(address => uint256) public balanceOf;
    mapping(address => mapping(address => uint256)) public allowance;

    function mint(address to, uint256 amount) external {
        balanceOf[to] += amount;
    }
    function approve(address spender, uint256 amount) external returns (bool) {
        allowance[msg.sender][spender] = amount;
        return true;
    }
    function transfer(address to, uint256 amount) external returns (bool) {
        require(balanceOf[msg.sender] >= amount, "insufficient");
        balanceOf[msg.sender] -= amount;
        balanceOf[to] += amount;
        return true;
    }
    function transferFrom(address from, address to, uint256 amount) external returns (bool) {
        require(allowance[from][msg.sender] >= amount, "insufficient allowance");
        require(balanceOf[from] >= amount, "insufficient balance");
        allowance[from][msg.sender] -= amount;
        balanceOf[from] -= amount;
        balanceOf[to] += amount;
        return true;
    }
}

contract UraceColdReserveTest {
    MockUSDC usdc;
    UraceColdReserve cold;
    address hot = address(0x1);
    address gov = address(0x2);
    address depositor = address(0x3);

    function setUp() external {
        usdc = new MockUSDC();
        cold = new UraceColdReserve(address(usdc), hot, gov, 86400);
        usdc.mint(depositor, 1_000_000e6);
    }

    // Test 1: deposit increases balance
    function testDeposit() external {
        vm.prank(depositor);
        usdc.approve(address(cold), 100e6);
        vm.prank(depositor);
        cold.deposit(100e6);
        assert(cold.balance() == 100e6);
    }

    // Test 2: scheduleReleaseToHot with timestamp < 24h reverts
    function testScheduleBeforeTimelockReverts() external {
        vm.prank(hot);
        vm.expectRevert("timelock not met");
        cold.scheduleReleaseToHot(50e6, block.timestamp + 3600);
    }

    // Test 7: pause blocks all state-changing calls
    function testPauseBlocksDeposit() external {
        vm.prank(gov);
        cold.pause();
        vm.prank(depositor);
        usdc.approve(address(cold), 100e6);
        vm.prank(depositor);
        vm.expectRevert("paused");
        cold.deposit(100e6);
    }

    // Test R4-h: deposit rejects zero amount
    function test_DepositRequiresNonZeroAmount() public {
        vm.prank(depositor);
        vm.expectRevert("zero amount");
        cold.deposit(0);
    }

    // Test R4-h: deposit emits DepositedWithToken with correct token address
    function test_DepositEmitsTokenInEvent() public {
        uint256 amt = 50e6;
        vm.prank(depositor);
        usdc.approve(address(cold), amt);
        vm.prank(depositor);
        vm.expectEmit(true, true, false, true);
        emit IUraceColdReserve.DepositedWithToken(depositor, address(usdc), amt);
        cold.deposit(amt);
    }
}
