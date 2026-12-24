// SPDX-License-Identifier: Apache-2.0
pragma solidity ^0.8.24;

/// @title UraceGovernanceQuorumAttestation
/// @notice On-chain record of off-chain governance approval for binary upgrades.
contract UraceGovernanceQuorumAttestation {
    address public immutable governance;
    mapping(bytes32 => bool) public ratified;

    event Ratified(bytes32 indexed candidateHash, uint256 at);

    constructor(address _governance) {
        require(_governance != address(0), "zero governance");
        governance = _governance;
    }

    function ratify(bytes32 candidateHash) external {
        require(msg.sender == governance, "not governance");
        require(!ratified[candidateHash], "already ratified");
        ratified[candidateHash] = true;
        emit Ratified(candidateHash, block.timestamp);
    }

    function isRatified(bytes32 candidateHash) external view returns (bool) {
        return ratified[candidateHash];
    }
}
