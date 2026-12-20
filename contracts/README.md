# URACE Cold Reserve Contracts

## Overview
`UraceColdReserve.sol` holds ≥80% of USDC backing outstanding UCR.
Principal flow (deposit, scheduleReleaseToHot, executeScheduledRelease) is immutable.
Only views are upgradable via `UraceColdReserveViewProxy`.

## Setup
```bash
curl -L https://foundry.paradigm.xyz | bash
foundryup
forge build
forge test --fuzz-runs 10000
```

## Deployment
```bash
forge script script/DeployColdReserve.s.sol --rpc-url $RPC_URL --private-key $PRIVATE_KEY --broadcast
```

## Security
- Run `slither .` and `mythril analyze UraceColdReserve.sol` before deployment.
- Audit focus: scheduleReleaseToHot monotonicity invariant.
- No arbitrary token sweeps — USDC address is immutable.
