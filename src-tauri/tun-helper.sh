#!/usr/bin/env bash
# PsiphonGUI TUN helper (test build). Runs as root via pkexec.
# Usage:
#   tun-helper.sh setup    <uid> <state-file>
#   tun-helper.sh teardown <state-file>
# Every step is logged to stdout with [TUN] prefix for the app Logs panel.
set -u

DEV="psiphon0"
TABLE="18081"
TUN_ADDR="10.0.0.1/24"
TUN_DNS="10.0.0.2"
MTU="${PSIPHON_TUN_MTU:-1400}"

log() { echo "[TUN] $*"; }

run() {
  log "+ $*"
  "$@"
  local rc=$?
  log "  exit=$rc"
  return $rc
}

run_allow_fail() {
  log "+ $*"
  "$@"
  local rc=$?
  log "  exit=$rc (ignored)"
  return 0
}

show_state() {
  log "--- ip route (main) ---"
  ip route 2>&1 | while IFS= read -r l; do log "  $l"; done
  log "--- ip -details link show $DEV ---"
  ip -details link show "$DEV" 2>&1 | while IFS= read -r l; do log "  $l"; done
  log "--- ip route show table $TABLE ---"
  ip route show table "$TABLE" 2>&1 | while IFS= read -r l; do log "  $l"; done
  log "--- ip rule ---"
  ip rule 2>&1 | while IFS= read -r l; do log "  $l"; done
  log "--- ip -6 rule ---"
  ip -6 rule 2>&1 | while IFS= read -r l; do log "  $l"; done
  log "--- resolv.conf ---"
  if [ -L /etc/resolv.conf ]; then log "  symlink -> $(readlink /etc/resolv.conf)"; fi
  while IFS= read -r l; do log "  $l"; done < /etc/resolv.conf 2>/dev/null
  if command -v resolvectl >/dev/null 2>&1; then
    log "--- resolvectl status (head) ---"
    resolvectl status 2>&1 | head -30 | while IFS= read -r l; do log "  $l"; done
  fi
}

detect_uplink() {
  # Interface of the current IPv4 default route.
  ip -4 route show default 2>/dev/null | awk '{for(i=1;i<=NF;i++) if($i=="dev"){print $(i+1); exit}}'
}

save_state() {
  local state_file="$1" uplink="$2"
  {
    echo "uplink=$uplink"
    echo "dev=$DEV"
    echo "table=$TABLE"
    echo "rp_uplink=$(cat "/proc/sys/net/ipv4/conf/$uplink/rp_filter" 2>/dev/null || echo '')"
    echo "rp_all=$(cat /proc/sys/net/ipv4/conf/all/rp_filter 2>/dev/null || echo '')"
    if [ -L /etc/resolv.conf ]; then
      echo "resolv_symlink=$(readlink /etc/resolv.conf)"
    else
      echo "resolv_symlink="
    fi
  } > "$state_file"
  # Back up resolv.conf content next to the state file.
  cp -a /etc/resolv.conf "${state_file}.resolv.bak" 2>/dev/null || true
  log "state saved to $state_file (uplink=$uplink)"
}

load_state() {
  local state_file="$1"
  uplink=""; rp_uplink=""; rp_all=""; resolv_symlink=""
  if [ -f "$state_file" ]; then
    # shellcheck disable=SC1090
    . "$state_file"
  fi
}

setup() {
  local uid="$1" state_file="$2"
  log "setup start uid=$uid state=$state_file"
  show_state

  local uplink
  uplink="$(detect_uplink)"
  if [ -z "$uplink" ]; then
    log "ERROR: no IPv4 default route / uplink interface found"
    exit 1
  fi
  log "uplink interface: $uplink"

  # Clean any stale setup first (idempotent).
  if ip link show "$DEV" >/dev/null 2>&1; then
    log "stale $DEV exists, tearing down first"
    teardown "$state_file" || true
  fi

  save_state "$state_file" "$uplink"

  # Create TUN owned by the calling user so the unprivileged core can open it.
  run ip tuntap add dev "$DEV" mode tun user "$uid" || exit 1
  run ip addr add "$TUN_ADDR" dev "$DEV" || exit 1
  run ip link set dev "$DEV" mtu "$MTU" up || exit 1

  # Loose reverse-path filtering on uplink + TUN (restored on teardown).
  run_allow_fail sysctl -w "net.ipv4.conf.$uplink.rp_filter=2"
  run_allow_fail sysctl -w "net.ipv4.conf.$DEV.rp_filter=2"
  run_allow_fail sysctl -w "net.ipv4.conf.all.rp_filter=2"

  # Policy routing: sockets explicitly bound to the uplink (the core's own
  # transport via -tunBindInterface) use the main table; everything else
  # goes through the TUN table. Main table itself stays untouched.
  run ip route add default dev "$DEV" src 10.0.0.1 table "$TABLE" || exit 1
  ip rule show | grep -q "^100:" && run_allow_fail ip rule del priority 100
  ip rule show | grep -q "^101:" && run_allow_fail ip rule del priority 101
  run ip rule add priority 100 oif "$uplink" table main || exit 1
  run ip rule add priority 101 table "$TABLE" || exit 1

  # Block nonlocal IPv6 so it cannot leak around the IPv4 tunnel.
  ip -6 rule show | grep -q "^101:" && run_allow_fail ip -6 rule del priority 101
  run_allow_fail ip -6 rule add priority 101 type unreachable

  # DNS through the tunnel: Psiphon transparent resolver 10.0.0.2.
  if command -v resolvectl >/dev/null 2>&1 && resolvectl status >/dev/null 2>&1; then
    log "using systemd-resolved per-link DNS"
    run_allow_fail resolvectl dns "$DEV" "$TUN_DNS"
    run_allow_fail resolvectl domain "$DEV" "~."
    # Prefer TUN DNS over uplink DNS.
    run_allow_fail resolvectl dns "$uplink" ""
  else
    log "systemd-resolved not active; writing /etc/resolv.conf (backup saved)"
    if [ -L /etc/resolv.conf ]; then rm -f /etc/resolv.conf; fi
    printf 'nameserver %s\n' "$TUN_DNS" > /etc/resolv.conf
    log "resolv.conf now: $(cat /etc/resolv.conf)"
  fi

  show_state
  log "UPLINK=$uplink"
  log "setup done"
}

teardown() {
  local state_file="$1"
  log "teardown start state=$state_file"
  load_state "$state_file"
  local uplink="${uplink:-}"

  ip rule show | grep -q "^101:" && run_allow_fail ip rule del priority 101
  ip rule show | grep -q "^100:" && run_allow_fail ip rule del priority 100
  ip -6 rule show | grep -q "^101:" && run_allow_fail ip -6 rule del priority 101
  run_allow_fail ip route flush table "$TABLE"

  if command -v resolvectl >/dev/null 2>&1 && resolvectl status >/dev/null 2>&1; then
    run_allow_fail resolvectl revert "$DEV"
    if [ -n "$uplink" ]; then
      # Ask NetworkManager/resolved to restore uplink DNS by reverting link;
      # if that leaves it empty, user can reconnect Wi-Fi. Log current state.
      run_allow_fail resolvectl revert "$uplink"
    fi
  fi

  # Restore resolv.conf if we replaced it (backup exists and current points to TUN DNS).
  if [ -f "${state_file}.resolv.bak" ]; then
    if grep -q "nameserver $TUN_DNS" /etc/resolv.conf 2>/dev/null; then
      if [ -n "${resolv_symlink:-}" ]; then
        rm -f /etc/resolv.conf
        ln -s "$resolv_symlink" /etc/resolv.conf
        log "resolv.conf symlink restored -> $resolv_symlink"
      else
        cp -a "${state_file}.resolv.bak" /etc/resolv.conf
        log "resolv.conf restored from backup"
      fi
    fi
    rm -f "${state_file}.resolv.bak"
  fi

  if ip link show "$DEV" >/dev/null 2>&1; then
    run_allow_fail ip link set dev "$DEV" down
    run_allow_fail ip link del dev "$DEV"
  else
    log "$DEV does not exist (already clean)"
  fi

  # Restore rp_filter values.
  if [ -n "$uplink" ] && [ -n "${rp_uplink:-}" ]; then
    run_allow_fail sysctl -w "net.ipv4.conf.$uplink.rp_filter=$rp_uplink"
  fi
  if [ -n "${rp_all:-}" ]; then
    run_allow_fail sysctl -w "net.ipv4.conf.all.rp_filter=$rp_all"
  fi

  rm -f "$state_file"
  show_state
  log "teardown done"
}

case "${1:-}" in
  setup)    setup "$2" "$3" ;;
  teardown) teardown "$2" ;;
  *) echo "usage: $0 setup <uid> <state-file> | teardown <state-file>" >&2; exit 2 ;;
esac
