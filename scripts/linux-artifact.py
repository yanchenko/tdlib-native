#!/usr/bin/env python3
"""Package/verify exact source-built Ubuntu 24.04 x86_64 TDLib runtime."""
import argparse,hashlib,json,os,pathlib,platform,re,shutil,subprocess
ROOT=pathlib.Path(__file__).resolve().parent.parent
SYSTEM_LIBS={'libssl.so.3','libcrypto.so.3','libz.so.1','libstdc++.so.6','libgcc_s.so.1',
             'libc.so.6','libm.so.6','libpthread.so.0','libdl.so.2','librt.so.1','libatomic.so.1',
             'ld-linux-x86-64.so.2'}
def digest(p):
    if p.is_symlink() or not p.is_file():raise SystemExit('nonregular artifact file')
    with p.open('rb') as f:return hashlib.file_digest(f,'sha256').hexdigest()
def run(*x):return subprocess.check_output(x,text=True,env={**os.environ,'LC_ALL':'C'}).strip()
def elf(path):
    if platform.system()!='Linux' or platform.machine()!='x86_64':raise SystemExit('expected Linux x86_64')
    header=run('readelf','-h',str(path))
    if not re.search(r'Machine:\s+Advanced Micro Devices X86-64',header):raise SystemExit('unexpected ELF architecture')
    dynamic=run('readelf','-d',str(path))
    if '(RPATH)' in dynamic or '(RUNPATH)' in dynamic:raise SystemExit('unapproved native runtime search path')
    deps=sorted(re.findall(r'\(NEEDED\).*?\[([^\]]+)\]',dynamic))
    if not deps or not set(deps).issubset(SYSTEM_LIBS):raise SystemExit(f'unexpected system dependencies: {deps}')
    versions=run('readelf','--version-info',str(path))
    required=sorted(set(re.findall(r'\b(?:GLIBCXX|GLIBC|CXXABI)_\d+(?:\.\d+)+\b',versions)))
    return {'architecture':'x86_64','system_dependencies':deps,'required_symbol_versions':required}
def pin():return json.loads((ROOT/'schema/pin.json').read_text())
def checksums(folder):
    return {str(p.relative_to(folder)):digest(p) for p in sorted((folder/'licenses').rglob('*')) if p.is_file()}
def pack(library,source,out):
    out.mkdir(parents=True,exist_ok=False)
    binary=out/'libtdjson.so';shutil.copyfile(library,binary)
    if digest(binary)!=digest(library):raise SystemExit('native binary copy mismatch')
    for raw in subprocess.check_output(['git','-C',str(source),'ls-files','-z']).split(b'\0'):
        if not raw:continue
        name=os.fsdecode(raw);rel=pathlib.PurePosixPath(name)
        if any(x in rel.name for x in ('LICENSE','COPYING','NOTICE','COPYRIGHT')):
            if rel.is_absolute() or '..' in rel.parts:raise SystemExit('unsafe license path')
            dest=out/'licenses/tdlib'/rel;dest.parent.mkdir(parents=True,exist_ok=True);shutil.copyfile(source/rel,dest)
    licenses=checksums(out)
    if licenses.get('licenses/tdlib/LICENSE_1_0.txt')!=pin()['license_sha256']:raise SystemExit('missing pinned TDLib license')
    manifest={'tdlib_pin':pin(),'wrapper_commit':os.environ['GITHUB_SHA'],'github_run_id':os.environ['GITHUB_RUN_ID'],
              'github_repository':os.environ['GITHUB_REPOSITORY'],'binary_sha256':digest(binary),'binary_size':binary.stat().st_size,
              'elf':elf(binary),'builder_os':run('lsb_release','-ds'),'compiler':run('c++','--version'),
              'cmake':run('cmake','--version'),'license_sha256':licenses,
              'runtime':'Ubuntu 24.04 x86_64 system shared libraries; no universal Linux compatibility claim'}
    (out/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
    (out/'SHA256SUMS').write_text(''.join(f'{digest(p)}  {p.relative_to(out)}\n' for p in sorted(out.rglob('*')) if p.is_file()))
def verify(folder,commit,run_id,repo):
    m=json.loads((folder/'manifest.json').read_text());binary=folder/'libtdjson.so'
    if m['tdlib_pin']!=pin() or m['wrapper_commit']!=commit or m['github_run_id']!=run_id or m['github_repository']!=repo:
        raise SystemExit('artifact source/workflow identity mismatch')
    if digest(binary)!=m['binary_sha256'] or binary.stat().st_size!=m['binary_size'] or elf(binary)!=m['elf']:
        raise SystemExit('artifact ELF/digest/size mismatch')
    licenses=checksums(folder)
    if licenses!=m['license_sha256'] or licenses.get('licenses/tdlib/LICENSE_1_0.txt')!=pin()['license_sha256']:
        raise SystemExit('artifact license mismatch')
    print(f"Verified Linux native artifact: {binary.stat().st_size} bytes; SHA256 {m['binary_sha256']}")
def main():
    p=argparse.ArgumentParser();g=p.add_mutually_exclusive_group(required=True)
    g.add_argument('--pack',nargs=3,metavar=('LIBRARY','TDLIB_SOURCE','OUT'));g.add_argument('--verify',type=pathlib.Path)
    p.add_argument('--expected-wrapper-commit');p.add_argument('--expected-run-id');p.add_argument('--expected-repository',default='yanchenko/tdlib-native')
    a=p.parse_args()
    if a.pack:pack(*(pathlib.Path(x) for x in a.pack))
    else:verify(a.verify,a.expected_wrapper_commit,a.expected_run_id,a.expected_repository)
if __name__=='__main__':main()
