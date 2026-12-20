#!/usr/bin/env bash
# Run from the repository root after cargo fetch --locked (Git Bash on Windows).
set -euo pipefail
if [[ $# != 2 ]]; then
  echo 'Usage: bash package.sh RUST_TARGET OUTPUT_DIRECTORY' >&2
  exit 2
fi
target=$1
name=collector
case "$target" in
  aarch64-apple-darwin)      platform=Darwin-arm64 ;;
  x86_64-apple-darwin)       platform=Darwin-x86_64 ;;
  aarch64-unknown-linux-gnu) platform=Linux-aarch64 ;;
  x86_64-unknown-linux-gnu)  platform=Linux-x86_64 ;;
  aarch64-pc-windows-msvc)   platform=Windows-ARM64; name=collector.exe ;;
  x86_64-pc-windows-msvc)    platform=Windows-AMD64; name=collector.exe ;;
  *) echo "Unsupported target: $target" >&2; exit 2 ;;
esac

# Ship only the fresh native build, never the multi-platform Git bundle.
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cargo build --manifest-path collector/Cargo.toml --locked --offline --release \
  --target-dir "$work/build" --target "$target" --bin collector --example offline
release=$work/build/$target/release
source_bin=$release/$name
package=token-jar/$platform
stage=$work/stage/$package
mkdir -p "$stage/plugin" "$work/verify"
for file in plugin.toml plugin/{host,window,providers,api,settings,accounts,card,quota,metrics,collector,platform}.luau; do
  [[ -f $file && ! -L $file ]]
  cp "$file" "$stage/$file"
done
cp "$source_bin" "$stage/$name"
chmod 755 "$stage/$name"
sha() {
  if command -v sha256sum >/dev/null; then sha256sum < "$1"; else shasum -a 256 < "$1"; fi | cut -d ' ' -f1
}
digest=$(sha "$source_bin")
[[ $digest =~ ^[0-9a-f]{64}$ ]]
printf '%s\n' "$digest" > "$stage/collector.sha256"
archive=token-jar-$platform.tar.gz
export COPYFILE_DISABLE=1
tar -czf "$work/$archive" -C "$work/stage" "$package"
tar -xzf "$work/$archive" -C "$work/verify"
copy=$work/verify/$package
diff -r "$stage" "$copy"
[[ -x $copy/$name && $(sha "$copy/$name") == "$digest" ]]
"$release/examples/offline" "$copy/$name"
mkdir -p "$2"
cp "$work/$archive" "$2/$archive"
cmp "$work/$archive" "$2/$archive"
printf '%s  %s\n' "$(sha "$2/$archive")" "$archive"
