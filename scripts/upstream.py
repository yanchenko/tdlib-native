#!/usr/bin/env python3
"""Discover official master and prepare a checked schema upgrade candidate."""
import argparse, hashlib, json, os, re, urllib.request
from pathlib import Path
ROOT=Path(__file__).resolve().parent.parent
PIN_FILE=ROOT/'schema/pin.json'
PIN=json.loads(PIN_FILE.read_text())
def fetch(url):
    with urllib.request.urlopen(urllib.request.Request(url,headers={'User-Agent':'tdlib-native-version-check'}),timeout=60) as r:
        return r.read()
def official(commit):
    if not re.fullmatch('[0-9a-f]{40}',commit): raise SystemExit('invalid upstream revision')
    url=f'https://raw.githubusercontent.com/tdlib/td/{commit}/'
    cmake=fetch(url+'CMakeLists.txt').decode()
    m=re.search(r'project\(TDLib VERSION (\d+\.\d+\.\d+) LANGUAGES',cmake)
    if not m: raise SystemExit('official version not found')
    schema=fetch(url+'td/generate/scheme/td_api.tl')
    digest=hashlib.sha256(schema).hexdigest()
    return {'version':m[1],'commit':commit,'schema_sha256':digest},schema
def changed(latest):
    return latest['version']!=PIN['version'] or latest['schema_sha256']!=PIN['schema_sha256']
def discover():
    commit=json.loads(fetch('https://api.github.com/repos/tdlib/td/commits/master'))['sha']
    latest,_=official(commit)
    print(json.dumps({'pin':PIN,'current':latest,'schema_or_version_changed':changed(latest)},indent=2))
    if os.environ.get('GITHUB_OUTPUT'):
        with open(os.environ['GITHUB_OUTPUT'],'a') as f:
            f.write(f"changed={'true' if changed(latest) else 'false'}\nversion={latest['version']}\ncommit={commit}\nschema_sha256={latest['schema_sha256']}\n")
def replace_once(path,pattern,replacement):
    text=path.read_text()
    updated,count=re.subn(pattern,replacement,text)
    if count!=1: raise SystemExit(f'expected exact metadata field in {path.name}')
    path.write_text(updated)
def prepare(expected):
    latest,schema=official(expected['commit'])
    if latest!=expected or not changed(latest): raise SystemExit('candidate no longer matches discovery or is unchanged')
    if tuple(map(int,latest['version'].split('.')))<tuple(map(int,PIN['version'].split('.'))):
        raise SystemExit('upstream downgrade is not an automatic update')
    url=f"https://raw.githubusercontent.com/tdlib/td/{latest['commit']}/LICENSE_1_0.txt"
    if hashlib.sha256(fetch(url)).hexdigest()!=PIN['license_sha256']:
        raise SystemExit('upstream license changed; review manually')
    # No executable source is downloaded or run. Candidate schema passes the
    # deterministic generator, whose accepted grammar is deliberately narrow.
    pin=dict(latest,license_sha256=PIN['license_sha256'])
    old= (ROOT/'Cargo.toml').read_text()
    version=re.search(r'^version = "(\d+)\.(\d+)\.(\d+)"$',old,re.M)
    if not version: raise SystemExit('crate version not found')
    major,minor,patch=map(int,version.groups())
    if major!=0: raise SystemExit('post-1.0 release requires explicit compatibility policy')
    schema_change=latest['schema_sha256']!=PIN['schema_sha256']
    new=f'{major}.{minor+1}.0' if schema_change else f'{major}.{minor}.{patch+1}'
    oldversion='.'.join(version.groups())
    replace_once(ROOT/'Cargo.toml',r'(?m)^version = "'+re.escape(oldversion)+r'"$',f'version = "{new}"')
    replace_once(ROOT/'Cargo.lock',r'(name = "tdlib-native"\nversion = ")'+re.escape(oldversion)+r'(")',lambda m:m[1]+new+m[2])
    replace_once(ROOT/'src/lib.rs',r'pub const TD_VERSION: &str = "[^"]+";',f'pub const TD_VERSION: &str = "{latest["version"]}";')
    replace_once(ROOT/'src/lib.rs',r'pub const TD_COMMIT: &str = "[0-9a-f]+";',f'pub const TD_COMMIT: &str = "{latest["commit"]}";')
    (ROOT/'schema/td_api.tl').write_bytes(schema)
    PIN_FILE.write_text(json.dumps(pin,indent=2)+'\n')
    print(json.dumps({'candidate':pin,'crate_version':new},indent=2))
def main():
    p=argparse.ArgumentParser();p.add_argument('--prepare',nargs=3,metavar=('VERSION','COMMIT','SHA256'));args=p.parse_args()
    if args.prepare:
        version,commit,digest=args.prepare
        if not re.fullmatch(r'\d+\.\d+\.\d+',version) or not re.fullmatch(r'[0-9a-f]{64}',digest):
            raise SystemExit('invalid candidate metadata')
        prepare({'version':version,'commit':commit,'schema_sha256':digest})
    else: discover()
if __name__=='__main__':main()
