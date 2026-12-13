#!/usr/bin/env bash
# Deploy a URACE bootstrap node to a remote VPS.
#
# Usage:
#   ./scripts/deploy_bootstrap_node.sh --host <IP_OR_HOSTNAME> [--port 9090] [--network testnet]
#
# Prerequisites on the remote host:
#   - SSH access (key-based, no password prompt)
#   - UFW / iptables: UDP <port> open inbound
#   - systemd (optional; used only when --systemd flag is provided)
#
# The script:
#   1. Builds the urace binary (or uses a pre-built one at URACE_BIN)
#   2. Copies it to the remote host via scp
#   3. Starts the bootstrap node (foreground, or systemd service with --systemd)
#   4. Prints the DNS TXT record line to publish

set -euo pipefail

# ── defaults ──────────────────────────────────────────────────────────────────
REMOTE_HOST=""
REMOTE_PORT="9090"
NETWORK="testnet"
SYSTEMD=false
SSH_USER="${SSH_USER:-root}"
REMOTE_DIR="/opt/urace-bootstrap"
URACE_BIN="${URACE_BIN:-}"

# ── argument parsing ──────────────────────────────────────────────────────────
while [[ $# -gt 0 ]]; do
    case "$1" in
        --host)      REMOTE_HOST="$2"; shift 2 ;;
        --port)      REMOTE_PORT="$2"; shift 2 ;;
        --network)   NETWORK="$2"; shift 2 ;;
        --systemd)   SYSTEMD=true; shift ;;
        --user)      SSH_USER="$2"; shift 2 ;;
        *) echo "Unknown option: $1"; exit 1 ;;
    esac
done

if [[ -z "$REMOTE_HOST" ]]; then
    echo "Usage: $0 --host <IP_OR_HOSTNAME> [--port 9090] [--network testnet] [--systemd]"
    exit 1
fi

SSH_TARGET="${SSH_USER}@${REMOTE_HOST}"

# ── step 1: build binary if not provided ─────────────────────────────────────
if [[ -z "$URACE_BIN" ]]; then
    echo "Building urace binary..."
    SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
    REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
    cargo build --release -p urace --manifest-path "$REPO_ROOT/core/Cargo.toml"
    URACE_BIN="$REPO_ROOT/core/target/release/urace"
fi

echo "Binary: $URACE_BIN"

# ── step 2: copy binary to remote host ───────────────────────────────────────
echo "Copying binary to ${SSH_TARGET}:${REMOTE_DIR}/..."
ssh "$SSH_TARGET" "mkdir -p ${REMOTE_DIR}/state"
scp "$URACE_BIN" "${SSH_TARGET}:${REMOTE_DIR}/urace"
ssh "$SSH_TARGET" "chmod +x ${REMOTE_DIR}/urace"

# ── step 3: start the bootstrap node ─────────────────────────────────────────
if [[ "$SYSTEMD" == "true" ]]; then
    echo "Installing systemd service on ${REMOTE_HOST}..."
    # Write unit file
    ssh "$SSH_TARGET" "cat > /etc/systemd/system/urace-bootstrap.service" <<EOF
[Unit]
Description=URACE Bootstrap Node (${NETWORK})
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
ExecStart=${REMOTE_DIR}/urace network bootstrap-node start --port ${REMOTE_PORT}
WorkingDirectory=${REMOTE_DIR}
Restart=on-failure
RestartSec=10

[Install]
WantedBy=multi-user.target
EOF
    ssh "$SSH_TARGET" "systemctl daemon-reload && systemctl enable urace-bootstrap && systemctl restart urace-bootstrap"
    echo "Service started: urace-bootstrap.service"
    echo "Check status:  ssh ${SSH_TARGET} systemctl status urace-bootstrap"
else
    echo "Starting bootstrap node in foreground on ${REMOTE_HOST}:${REMOTE_PORT}..."
    echo "(Run with --systemd for a persistent service)"
    ssh -t "$SSH_TARGET" "${REMOTE_DIR}/urace network bootstrap-node start --port ${REMOTE_PORT}"
fi

# ── step 4: print DNS TXT record ─────────────────────────────────────────────
echo ""
echo "Once the node has started, retrieve the DNS TXT record with:"
echo "  ssh ${SSH_TARGET} '${REMOTE_DIR}/urace network bootstrap-node addr'"
echo ""
echo "Then publish to your DNS provider:"
echo "  _urace-peers.urace.dev IN TXT \"<addr output from above>\""
