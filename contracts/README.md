# UraceColdReserve Contracts

Immutable Solidity escrow holding ≥80% of USDC backing outstanding UCR. Principal flow (deposit, schedule, execute) is non-upgradable. Only the view periphery is upgradable via `UraceColdReserveViewProxy`.

## Running tests

Requires [Foundry](https://getfoundry.sh/) and OpenZeppelin contracts:

```sh
cd contracts
forge install OpenZeppelin/openzeppelin-contracts
forge test --fuzz-runs 10000
```
