#!/usr/bin/env sh
# install-recommended.sh — POSIX installer for URACE's recommended helper tools.
#
# Mirrors scripts/install-recommended.ps1. Logical parity is enforced by the
# script-parity integration test under tests/.
#
# Tools (optional, not required for URACE to run):
#   * serena   — symbol-first code navigation (uvx)
#   * ast-grep — bulk pattern refactor (cargo)
#   * caveman  — terse-voice helper (uvx)
#
# Flags:
#   --serena-only     install only serena
#   --ast-grep-only   install only ast-grep
#   --caveman-only    install only caveman
#   --help            print this help
#
# Exit code is non-zero only when the user asked for a *specific* tool and
# the install failed. A full --recommended run is best-effort and ignores
# per-tool failures (reported, but do not fail the batch).

set -u

SERENA_ONLY=0
AST_GREP_ONLY=0
CAVEMAN_ONLY=0

print_help() {
  sed -n '2,20p' "$0"
}

for arg in "$@"; do
  case "$arg" in
    --serena-only)   SERENA_ONLY=1 ;;
    --ast-grep-only) AST_GREP_ONLY=1 ;;
    --caveman-only)  CAVEMAN_ONLY=1 ;;
    -h|--help)       print_help; exit 0 ;;
    *) echo "unknown flag: $arg" >&2; exit 2 ;;
  esac
done

specific_requested=$((SERENA_ONLY + AST_GREP_ONLY + CAVEMAN_ONLY))

# install_if_absent BIN_NAME DISPLAY_NAME CMD...
# Returns 0 on success/already-present, non-zero on install failure.
install_if_absent() {
  bin="$1"; shift
  display="$1"; shift
  if command -v "$bin" >/dev/null 2>&1; then
    echo "  [skip] $display — already installed"
    return 0
  fi
  echo "  [install] $display — $*"
  if "$@"; then
    echo "  [ok]   $display installed"
    return 0
  fi
  echo "  [fail] $display install exited non-zero" >&2
  return 1
}

check_prereq() {
  bin="$1"; url="$2"
  if command -v "$bin" >/dev/null 2>&1; then
    return 0
  fi
  echo "  [warn] prerequisite '$bin' missing — install from $url" >&2
  return 1
}

install_serena() {
  check_prereq uv "https://docs.astral.sh/uv/getting-started/installation/" || return 1
  install_if_absent serena "serena" uvx install "git+https://github.com/oraios/serena"
}

install_ast_grep() {
  check_prereq cargo "https://rustup.rs" || return 1
  install_if_absent sg "ast-grep" cargo install ast-grep --locked
}

install_caveman() {
  check_prereq uv "https://docs.astral.sh/uv/getting-started/installation/" || return 1
  install_if_absent caveman "caveman" uvx install caveman
}

echo "URACE recommended-tool installer"

batch_failures=0
specific_failure=0

if [ "$specific_requested" -eq 0 ]; then
  install_serena   || batch_failures=$((batch_failures+1))
  install_ast_grep || batch_failures=$((batch_failures+1))
  install_caveman  || batch_failures=$((batch_failures+1))
else
  [ "$SERENA_ONLY"   -eq 1 ] && { install_serena   || specific_failure=1; }
  [ "$AST_GREP_ONLY" -eq 1 ] && { install_ast_grep || specific_failure=1; }
  [ "$CAVEMAN_ONLY"  -eq 1 ] && { install_caveman  || specific_failure=1; }
fi

if [ "$specific_failure" -eq 1 ]; then
  exit 1
fi

if [ "$batch_failures" -gt 0 ]; then
  echo "(batch run: $batch_failures tool(s) failed — see output above)"
fi
exit 0
