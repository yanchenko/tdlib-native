#!/usr/bin/env python3
"""Reproducible exact shared-library size and raw binary gzip measurement."""
import argparse,gzip,hashlib,json,pathlib
class Count:
    def __init__(self):self.size=0
    def write(self,data):self.size+=len(data);return len(data)
    def flush(self):pass
    def tell(self):return self.size
def measure(path):
    sink=Count(); digest=hashlib.sha256(); raw=0
    with path.open('rb') as src,gzip.GzipFile(filename='',mode='wb',fileobj=sink,compresslevel=9,mtime=0) as dst:
        while chunk:=src.read(1024*1024):
            raw+=len(chunk);digest.update(chunk);dst.write(chunk)
    if raw!=path.stat().st_size:raise SystemExit('native library changed during size measurement')
    return {'file':path.name,'uncompressed_bytes':raw,'gzip9_bytes':sink.size,'sha256':digest.hexdigest(),
            'build_profile':'CMake Release','post_build_stripping':False}
def main():
    p=argparse.ArgumentParser();p.add_argument('library',type=pathlib.Path);a=p.parse_args()
    print(json.dumps(measure(a.library),sort_keys=True))
if __name__=='__main__':main()
