#!/usr/bin/env python3
"""Pack/extract deterministic compressed native artifact (regular files only)."""
import argparse,gzip,hashlib,json,pathlib,tarfile
MAX_FILE=256*1024*1024
MAX_TOTAL=1024*1024*1024
MAX_FILES=5000
def sha(p):
    with p.open('rb') as f:return hashlib.file_digest(f,'sha256').hexdigest()
def pack(folder,archive):
    paths=sorted(p for p in folder.rglob('*') if p.is_file())
    if not paths or len(paths)>MAX_FILES:raise SystemExit('invalid artifact file count')
    total=0
    archive.parent.mkdir(parents=True,exist_ok=True)
    with archive.open('xb') as raw,gzip.GzipFile(filename='',mode='wb',fileobj=raw,compresslevel=9,mtime=0) as compressed,tarfile.open(fileobj=compressed,mode='w|',format=tarfile.PAX_FORMAT) as tar:
        for path in paths:
            if path.is_symlink() or not path.resolve().is_relative_to(folder.resolve()):raise SystemExit('nonregular artifact path')
            size=path.stat().st_size;total+=size
            if size>MAX_FILE or total>MAX_TOTAL:raise SystemExit('native artifact size limit')
            info=tarfile.TarInfo(str(path.relative_to(folder)));info.size=size;info.mode=0o644;info.mtime=0
            with path.open('rb') as f:tar.addfile(info,f)
    data={'archive':archive.name,'uncompressed_file_bytes':total,'compressed_archive_bytes':archive.stat().st_size,'sha256':sha(archive)}
    archive.with_suffix(archive.suffix+'.json').write_text(json.dumps(data,indent=2)+'\n')
    print(json.dumps(data,sort_keys=True))
def extract(archive,folder):
    if archive.stat().st_size>MAX_TOTAL:raise SystemExit('compressed artifact size limit')
    meta=json.loads(archive.with_suffix(archive.suffix+'.json').read_text())
    if meta['archive']!=archive.name or meta['sha256']!=sha(archive) or meta['compressed_archive_bytes']!=archive.stat().st_size:raise SystemExit('compressed archive digest/size mismatch')
    folder.mkdir(parents=True,exist_ok=False)
    seen=set();total=0
    with tarfile.open(archive,'r|gz') as tar:
        for info in tar:
            rel=pathlib.PurePosixPath(info.name)
            if not info.isfile() or '\\' in info.name or rel.is_absolute() or '..' in rel.parts or not rel.parts or rel in seen or info.size<0 or info.size>MAX_FILE:
                raise SystemExit('unsafe artifact archive entry')
            total+=info.size;seen.add(rel)
            if len(seen)>MAX_FILES or total>MAX_TOTAL:raise SystemExit('native artifact expansion limit')
            target=folder.joinpath(*rel.parts);target.parent.mkdir(parents=True,exist_ok=True)
            source=tar.extractfile(info)
            if source is None:raise SystemExit('missing archive file')
            with target.open('xb') as dst:
                remaining=info.size
                while remaining:
                    b=source.read(min(remaining,1024*1024))
                    if not b:raise SystemExit('truncated archive member')
                    dst.write(b);remaining-=len(b)
    sums=folder/'SHA256SUMS'
    if total!=meta['uncompressed_file_bytes'] or not (folder/'manifest.json').is_file() or not sums.is_file():raise SystemExit('artifact archive manifest/size mismatch')
    # Verify every extracted file, never treat a manifest path as a command or
    # read outside the bounded set of regular archive members.
    if sums.stat().st_size>1024*1024:raise SystemExit('checksum manifest limit')
    checked=set()
    for line in sums.read_text(encoding='utf-8').splitlines():
        expected,sep,name=line.partition('  ');rel=pathlib.PurePosixPath(name)
        if not sep or len(expected)!=64 or any(c not in '0123456789abcdef' for c in expected) or rel not in seen or rel in checked or rel==pathlib.PurePosixPath('SHA256SUMS'):
            raise SystemExit('unsafe/incomplete checksum manifest')
        if sha(folder.joinpath(*rel.parts))!=expected:raise SystemExit('inner artifact checksum mismatch')
        checked.add(rel)
    if checked!=seen-{pathlib.PurePosixPath('SHA256SUMS')}:raise SystemExit('artifact checksum coverage mismatch')
    print(f'Verified archive {archive.name}: {archive.stat().st_size} bytes compressed; {total} bytes extracted')
def main():
    p=argparse.ArgumentParser();g=p.add_mutually_exclusive_group(required=True)
    g.add_argument('--pack',nargs=2,metavar=('DIRECTORY','ARCHIVE'));g.add_argument('--extract',nargs=2,metavar=('ARCHIVE','DIRECTORY'));a=p.parse_args()
    (pack if a.pack else extract)(*(pathlib.Path(x) for x in (a.pack or a.extract)))
if __name__=='__main__':main()
