#!/usr/bin/env python3
"""Initialize a real historical upstream pin in an explicitly isolated worktree.

Not a release command, and intentionally refuses main or non-rehearsal branches.
The ordinary upstream.py then exercises an actual newer official version.
"""
import argparse,hashlib,json,re,subprocess
from importlib import import_module
from pathlib import Path
upstream=import_module('upstream')
ROOT=Path(__file__).resolve().parent.parent
def git(*args):return subprocess.check_output(['git','-C',str(ROOT),*args],text=True).strip()
def main():
    p=argparse.ArgumentParser()
    p.add_argument('--initialize',nargs=2,required=True,metavar=('OLDER_VERSION','OFFICIAL_COMMIT'))
    a=p.parse_args();version,commit=a.initialize
    branch=git('branch','--show-current')
    if not re.fullmatch(r'rehearsal/tdlib-\d+\.\d+\.\d+-base',branch) or branch!=f'rehearsal/tdlib-{version}-base':
        raise SystemExit('initialize only an explicit isolated historical rehearsal branch')
    if git('status','--porcelain'):raise SystemExit('rehearsal worktree must be clean')
    latest,schema=upstream.official(commit)
    if latest['version']!=version:raise SystemExit('historical CMake version mismatch')
    if tuple(map(int,version.split('.')))>=tuple(map(int,upstream.PIN['version'].split('.'))):
        raise SystemExit('rehearsal only accepts an older actual upstream version')
    url=f'https://raw.githubusercontent.com/tdlib/td/{commit}/LICENSE_1_0.txt'
    if hashlib.sha256(upstream.fetch(url)).hexdigest()!=upstream.PIN['license_sha256']:
        raise SystemExit('historical license differs; manual review required')
    pin=dict(latest,license_sha256=upstream.PIN['license_sha256'])
    upstream.replace_once(ROOT/'src/lib.rs',r'pub const TD_VERSION: &str = "[^"]+";',f'pub const TD_VERSION: &str = "{version}";')
    upstream.replace_once(ROOT/'src/lib.rs',r'pub const TD_COMMIT: &str = "[0-9a-f]+";',f'pub const TD_COMMIT: &str = "{commit}";')
    (ROOT/'schema/td_api.tl').write_bytes(schema)
    (ROOT/'schema/pin.json').write_text(json.dumps(pin,indent=2)+'\n')
    print(json.dumps({'historical_rehearsal_pin':pin,'publication':'forbidden'},indent=2))
if __name__=='__main__':main()
