#!/usr/bin/env bash
# Produce a pinned source-built artifact with no third-party dynamic dependencies.
set -euo pipefail
cd "$(dirname "$0")/.."
root="$PWD"
[ "$(uname -s)" = Darwin ] && [ "$(uname -m)" = arm64 ]
out="$root/native-build/macos-artifact"
[ ! -e "$out" ]
mkdir -p "$out/licenses/tdlib"
lib="$(find "$root/native-build/build" -type f -name 'libtdjson*.dylib')"
[ -n "$lib" ] && [ "$(printf '%s\n' "$lib" | wc -l | tr -d ' ')" = 1 ]
cp "$lib" "$out/libtdjson.dylib"
codesign --force --sign - "$out/libtdjson.dylib"
# Include tracked official license files at exact pinned source paths.
src="$root/native-build/td"
while IFS= read -r path; do
  case "$path" in
    *LICENSE*|*COPYING*|*NOTICE*|*COPYRIGHT*) mkdir -p "$out/licenses/tdlib/$(dirname "$path")"; cp "$src/$path" "$out/licenses/tdlib/$path" ;;
  esac
done < <(git -C "$src" ls-files)
[ -f "$out/licenses/tdlib/LICENSE_1_0.txt" ]
openssl_root="$(cd "$(brew --prefix openssl@3)" && pwd -P)"
openssl_license="$(find "$openssl_root" -type f \( -name LICENSE.txt -o -name LICENSE \) -print -quit)"
[ -n "$openssl_license" ] || { echo "OpenSSL license not installed; refuse redistribution" >&2; exit 1; }
mkdir -p "$out/licenses/openssl"
grep -q 'Apache License' "$openssl_license" || { echo "Unexpected OpenSSL license; review manually" >&2; exit 1; }
cp "$openssl_license" "$out/licenses/openssl/LICENSE"
# Preserve upstream attribution and notices if present in installed distribution.
while IFS= read -r notice; do
  rel="${notice#"$openssl_root"/}"
  mkdir -p "$out/licenses/openssl/$(dirname "$rel")"
  cp "$notice" "$out/licenses/openssl/$rel"
done < <(find "$openssl_root" -type f \( -name NOTICE -o -name NOTICE.txt -o -name COPYRIGHT -o -name AUTHORS.md \) -print)
OPENSSL_ROOT="$openssl_root" ARTIFACT_DIR="$out" python3 - <<'PY'
from pathlib import Path
import hashlib,json,os,platform,subprocess,sys
import importlib.util
spec=importlib.util.spec_from_file_location('verify_artifact','scripts/verify-macos-artifact.py')
module=importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
inspect=module.inspect_binary
root=Path(os.environ['ARTIFACT_DIR'])
lib=root/'libtdjson.dylib'
def sha(p):
    with p.open('rb') as f: return hashlib.file_digest(f,'sha256').hexdigest()
def cmd(*x):return subprocess.check_output(x,text=True).strip()
pin=json.loads(Path('schema/pin.json').read_text())
manifest={'tdlib_pin':pin,
          'wrapper_commit':os.environ['GITHUB_SHA'],'github_run_id':os.environ['GITHUB_RUN_ID'],
          'github_repository':os.environ['GITHUB_REPOSITORY'],
          'openssl_static_archives':{name:sha(Path(os.environ['OPENSSL_ROOT'])/'lib'/name) for name in ['libssl.a','libcrypto.a']},'binary_sha256':sha(lib),'binary_size':lib.stat().st_size,
          'mach_o':inspect(lib),'builder_macos':platform.mac_ver()[0],
          'compiler':cmd('xcrun','clang','--version'),
          'cmake':cmd('cmake','--version'),
          'openssl':cmd(os.environ['OPENSSL_ROOT']+'/bin/openssl','version','-a'),
          'license_sha256':{str(p.relative_to(root)):sha(p) for p in sorted((root/'licenses').rglob('*')) if p.is_file()},
          'signature':'ad-hoc (not publisher identity)'}
(root/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
(root/'SHA256SUMS').write_text(''.join(f'{sha(p)}  {p.relative_to(root)}\n' for p in sorted(root.rglob('*')) if p.is_file()))
PY
python3 scripts/verify-macos-artifact.py "$out" --expected-wrapper-commit "$GITHUB_SHA" --expected-run-id "$GITHUB_RUN_ID" --expected-repository "$GITHUB_REPOSITORY"
