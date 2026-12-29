#!/usr/bin/env bash
# Explicit tool: fetch and build the exact official source, not a downloaded binary.
set -euo pipefail
cd "$(dirname "$0")/.."
root="$PWD"
buildroot="${1:-$root/native-build}"
mkdir -p "$buildroot"
buildroot="$(cd "$buildroot" && pwd)"
[ "$buildroot" != "$root" ] || { echo "Use a separate build directory" >&2; exit 1; }
readarray_pin="$(python3 -c 'import json; p=json.load(open("schema/pin.json")); print(p["commit"]+" "+p["schema_sha256"])')"
read -r commit digest <<< "$readarray_pin"
src="$buildroot/td"
if [ ! -d "$src/.git" ]; then
  git init "$src"
  git -C "$src" remote add origin https://github.com/tdlib/td.git
  git -C "$src" fetch --depth=1 origin "$commit"
  git -C "$src" checkout --detach FETCH_HEAD
fi
[ "$(git -C "$src" rev-parse HEAD)" = "$commit" ]
[ -z "$(git -C "$src" status --porcelain)" ]
python3 - "$src" "$digest" <<'PY'
import hashlib,sys,pathlib
p=pathlib.Path(sys.argv[1])/'td/generate/scheme/td_api.tl'
assert hashlib.sha256(p.read_bytes()).hexdigest()==sys.argv[2],"schema digest mismatch"
PY
# Source is pinned. For reproducible binary builds, additionally pin the host
# compiler, OS and system dependency binaries; this script does not claim those.
extra=()
if [ "${TDLIB_MACOS_ARM64:-0}" = 1 ]; then
  [ "$(uname -s)" = Darwin ] && [ "$(uname -m)" = arm64 ] || { echo "Expected Apple Silicon runner" >&2; exit 1; }
  openssl_root="$(brew --prefix openssl@3)"
  [ -f "$openssl_root/lib/libssl.a" ] && [ -f "$openssl_root/lib/libcrypto.a" ] || { echo "Static OpenSSL unavailable" >&2; exit 1; }
  extra+=("-DCMAKE_OSX_ARCHITECTURES=arm64" "-DCMAKE_OSX_DEPLOYMENT_TARGET=15.0" "-DOPENSSL_ROOT_DIR=$openssl_root" "-DOPENSSL_USE_STATIC_LIBS=TRUE")
fi
cmake -S "$src" -B "$buildroot/build" -DCMAKE_BUILD_TYPE=Release "${extra[@]}" \
  -DTD_ENABLE_LTO=OFF -DTD_INSTALL_STATIC_LIBRARIES=OFF
cmake --build "$buildroot/build" --target tdjson --parallel "${TDLIB_BUILD_JOBS:-2}"
native_files="$(find "$buildroot/build" -type f \( -name 'libtdjson.so*' -o -name 'libtdjson*.dylib' -o -name 'tdjson.dll' \) -print)"
test -n "$native_files"
while IFS= read -r native; do
  printf 'Built native shared library: %s\n' "$native"
  python3 scripts/native-size.py "$native"
done <<< "$native_files"
