#!/usr/bin/env bash
# Bootstrap node launcher for URACE.
# A bootstrap node is a well-known, publicly reachable peer that new nodes
# contact to join the network. It must have a public IP and an open UDP port.
set -euo pipefail

PORT=7301
PEER_ID=""
DRY_RUN=false

usage() {
    echo "Usage: $0 --peer-id ID [--port PORT] [--dry-run]"
    echo ""
    echo "  --peer-id  ID     Node identity string (required, e.g. SHA-256 of public key)"
    echo "  --port     PORT   UDP listen port (default: 7301, range: 1024-65535)"
    echo "  --dry-run         Validate arguments and print the launch command without executing"
    exit 1
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --port)     PORT="$2";    shift 2 ;;
        --peer-id)  PEER_ID="$2"; shift 2 ;;
        --dry-run)  DRY_RUN=true; shift   ;;
        -h|--help)  usage ;;
        *) echo "Unknown option: $1"; usage ;;
    esac
done

# Validate peer-id
if [[ -z "$PEER_ID" ]]; then
    echo "Error: --peer-id is required" >&2
    usage
fi

# Validate port range
if ! [[ "$PORT" =~ ^[0-9]+$ ]] || (( PORT < 1024 || PORT > 65535 )); then
    echo "Error: port must be an integer in range 1024-65535 (got: $PORT)" >&2
    exit 1
fi

# Bootstrap nodes must not bootstrap from other peers —
# they are the entry point for the network.
export URACE_BOOTSTRAP_PEERS=""

CMD=(urace run --p2p --port "$PORT" --peer-id "$PEER_ID" --advertise)

if "$DRY_RUN"; then
    echo "Validation passed (dry run)"
    echo "Would execute: ${CMD[*]}"
    echo "  URACE_BOOTSTRAP_PEERS=''"
    exit 0
fi

# Validate urace binary (only needed for real launch)
if ! command -v urace &>/dev/null; then
    echo "Error: 'urace' not found in PATH — build with: cd core && cargo build --release" >&2
    exit 1
fi

echo "Starting URACE bootstrap node on port $PORT (peer-id: $PEER_ID)"
exec "${CMD[@]}"
