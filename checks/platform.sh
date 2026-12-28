#!/bin/sh
# Run the production module in Tern's Luau VM with synthetic machine reports.
set -eu
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
fixture=$root/token-jar
mkdir -p "$fixture/plugin" "$fixture/bin" "$fixture/archive" "$root/home"
# The stand-in host defines no settings block, so do not declare one.
sed '/^\[\[blocks\]\]/,$d' plugin.toml > "$fixture/plugin.toml"
cp plugin/window.luau "$fixture/plugin/"
{
  echo 'local function module(tern)'
  cat plugin/platform.luau
  echo 'end'
  cat checks/platform.luau
} > "$fixture/plugin/host.luau"
echo "plugins load $fixture" > "$root/check.txt"
env -i HOME="$root/home" PATH=/usr/bin:/bin SHELL=/bin/sh STENCIL_LOG_DIR="$root/logs" \
  "$(command -v tern)" shot "$root/check.txt" --out "$root/out" --theme light
test "$(cat "$fixture/result")" = passed
