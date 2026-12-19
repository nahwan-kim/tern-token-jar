#!/bin/sh
# Run the production module in Tern's Luau VM with synthetic machine reports.
set -eu
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
fixture=$root/crates/plugins/fixtures/token-jar
mkdir -p "$fixture/plugin" "$fixture/bin" "$fixture/archive" "$root/crates/tern" "$root/home"
cp plugin.toml "$fixture/"
cp plugin/window.luau "$fixture/plugin/"
{
  echo 'local function module(tern)'
  cat plugin/platform.luau
  echo 'end'
  cat checks/platform.luau
} > "$fixture/plugin/host.luau"
echo 'plugins fixtures' > "$root/check.txt"
env -i HOME="$root/home" PATH=/usr/bin:/bin SHELL=/bin/sh STENCIL_LOG_DIR="$root/logs" \
  STENCIL_FIXTURE_ROOT="$root/crates/tern" "$(command -v tern)" shot "$root/check.txt" --out "$root/out" --theme light
test "$(cat "$fixture/result")" = passed
