// SPDX-License-Identifier: Apache-2.0
pragma solidity ^0.8.24;

/// @title UraceBuilderTrustRoot
/// @notice On-chain list of trusted builder Ed25519 pubkeys; governance-rotatable.
contract UraceBuilderTrustRoot {
    address public immutable governance;
    uint256 public quorum;
    mapping(string => bytes32) public builders; // builder_id => pubkey hash

    event BuilderAdded(string builderId, bytes32 pubkeyHash);
    event BuilderRemoved(string builderId);
    event QuorumUpdated(uint256 newQuorum);

    constructor(address _governance, uint256 _quorum) {
        require(_governance != address(0), "zero governance");
        require(_quorum > 0, "zero quorum");
        governance = _governance;
        quorum = _quorum;
    }

    modifier onlyGovernance() {
        require(msg.sender == governance, "not governance");
        _;
    }

    function addBuilder(string calldata builderId, bytes32 pubkeyHash) external onlyGovernance {
        require(pubkeyHash != bytes32(0), "zero pubkey");
        builders[builderId] = pubkeyHash;
        emit BuilderAdded(builderId, pubkeyHash);
    }

    function removeBuilder(string calldata builderId) external onlyGovernance {
        delete builders[builderId];
        emit BuilderRemoved(builderId);
    }

    function setQuorum(uint256 newQuorum) external onlyGovernance {
        require(newQuorum > 0, "zero quorum");
        quorum = newQuorum;
        emit QuorumUpdated(newQuorum);
    }

    function isTrusted(string calldata builderId, bytes32 pubkeyHash) external view returns (bool) {
        return builders[builderId] == pubkeyHash;
    }
}
