#!/bin/bash

# Shared release-verification helpers. Callers own traps and evidence retention.

forge_write_offline_profile() {
  local profile=$1
  cat > "$profile" <<'EOF'
(version 1)
(allow default)
(deny network*)
EOF
}

forge_seed_release_smoke() {
  local root=$1 data_dir=$2
  PATH="$HOME/.cargo/bin:$PATH" cargo run --quiet --locked --manifest-path "$root/Cargo.toml" \
    -p forge-core --example seed_release_smoke -- "$data_dir"
}

forge_restricted() {
  local profile=$1 home_dir=$2 data_dir=$3
  shift 3
  env -i \
    HOME="$home_dir" \
    PATH=/usr/bin:/bin \
    TMPDIR="${TMPDIR:-/tmp}" \
    FORGE_ENV=test \
    FORGE_DATA_DIR="$data_dir" \
    /usr/bin/sandbox-exec -f "$profile" "$@"
}

forge_stop_packaged_desktop() {
  local desktop=$1 wrapper_pid=${2:-}
  if [[ -n "$wrapper_pid" ]] && kill -0 "$wrapper_pid" 2>/dev/null; then
    kill "$wrapper_pid" 2>/dev/null || true
    wait "$wrapper_pid" 2>/dev/null || true
  fi
  # sandbox-exec can exit before WebKit's app process. Callers establish that
  # this exact artifact was absent before launch and use only disposable data.
  local pid
  for pid in $(pgrep -f -x -- "$desktop" || true); do
    kill "$pid" 2>/dev/null || true
  done
  sleep 1
  for pid in $(pgrep -f -x -- "$desktop" || true); do
    kill -KILL "$pid" 2>/dev/null || true
  done
}
