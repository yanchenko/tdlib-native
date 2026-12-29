#!/usr/bin/env python3
"""Verify exact pinned, self-contained Apple Silicon TDLib CI artifact."""
import argparse, hashlib, json, pathlib, subprocess, re
ROOT=pathlib.Path(__file__).resolve().parent.parent
def digest(p):
    if p.is_symlink() or not p.is_file(): raise SystemExit(f"not a regular file: {p.name}")
    with p.open('rb') as f: return hashlib.file_digest(f,'sha256').hexdigest()
def inspect_binary(path):
    def command(*args): return subprocess.check_output(args,text=True).strip()
    arch=command('lipo','-archs',str(path))
    if arch!='arm64': raise SystemExit(f'expected arm64, got {arch!r}')
    build=command('xcrun','vtool','-show-build',str(path))
    if not re.search(r'\bplatform\s+MACOS\b',build): raise SystemExit('not a macOS Mach-O platform')
    minos=re.search(r'\bminos\s+(\d+\.\d+(?:\.\d+)?)',build)
    if not minos or minos[1] not in ('15.0','15.0.0'): raise SystemExit('unexpected deployment target')
    # First line is the filename; next line is this dylib's install ID.
    dep_lines=command('otool','-L',str(path)).splitlines()[2:]
    deps=[x.strip().split(' (compatibility version',1)[0] for x in dep_lines]
    if not deps or any(not p.startswith(('/usr/lib/','/System/Library/')) for p in deps):
        raise SystemExit(f'non-system runtime dependency: {deps!r}')
    subprocess.run(['codesign','--verify','--strict',str(path)],check=True)
    signature=subprocess.run(['codesign','--display','--verbose=4',str(path)],check=True,text=True,capture_output=True)
    if 'Signature=adhoc' not in signature.stderr.splitlines() or 'TeamIdentifier=not set' not in signature.stderr.splitlines():
        raise SystemExit('expected explicitly ad-hoc signature (not a publisher identity)')
    return {'architecture':arch,'minimum_macos':minos[1],'dynamic_dependencies':deps,'signature':'ad-hoc'}
def main():
    p=argparse.ArgumentParser();p.add_argument('artifact',type=pathlib.Path);p.add_argument('--expected-wrapper-commit',required=True);p.add_argument('--expected-run-id',required=True);p.add_argument('--expected-repository',default='yanchenko/tdlib-native');a=p.parse_args()
    folder=a.artifact.resolve()
    pin=json.loads((ROOT/'schema/pin.json').read_text())
    manifest=json.loads((folder/'manifest.json').read_text())
    if manifest['wrapper_commit']!=a.expected_wrapper_commit or manifest['github_run_id']!=a.expected_run_id or manifest['github_repository']!=a.expected_repository:
        raise SystemExit('artifact is not from the expected workflow commit/run')
    if manifest['tdlib_pin']!=pin: raise SystemExit('artifact native pin mismatch')
    archives=manifest['openssl_static_archives']
    if set(archives)!={'libssl.a','libcrypto.a'} or any(not re.fullmatch(r'[0-9a-f]{64}',h) for h in archives.values()): raise SystemExit('missing OpenSSL archive provenance')
    binary=folder/'libtdjson.dylib'
    if digest(binary)!=manifest['binary_sha256'] or binary.stat().st_size!=manifest['binary_size']:
        raise SystemExit('artifact binary digest/size mismatch')
    licenses=manifest['license_sha256']
    if licenses.get('licenses/tdlib/LICENSE_1_0.txt')!=pin['license_sha256'] or 'licenses/openssl/LICENSE' not in licenses:
        raise SystemExit('required TDLib/OpenSSL license provenance missing')
    for name,expected in licenses.items():
        rel=pathlib.PurePosixPath(name)
        if rel.is_absolute() or '..' in rel.parts or rel.parts[0]!='licenses':
            raise SystemExit('invalid license path')
        if not (folder/name).resolve().is_relative_to(folder): raise SystemExit('license path escapes artifact')
        if digest(folder/name)!=expected: raise SystemExit('license digest mismatch')
    if inspect_binary(binary)!=manifest['mach_o']: raise SystemExit('Mach-O metadata mismatch')
    print(f"Verified {binary.name}: TDLib {pin['version']} {pin['commit']} {manifest['binary_sha256']}")
if __name__=='__main__':main()
