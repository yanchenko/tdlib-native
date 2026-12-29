import importlib.util,pathlib,tempfile,unittest,tarfile,io,json
def load(name):
    spec=importlib.util.spec_from_file_location(name,pathlib.Path(__file__).with_name(name+'.py'))
    module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module);return module
archive=load('native-archive');size=load('native-size')
class Tests(unittest.TestCase):
    def test_deterministic_roundtrip_and_sizes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=pathlib.Path(tmp);folder=root/'source';folder.mkdir()
            (folder/'manifest.json').write_text('{}')
            lib=folder/'libtdjson';lib.write_bytes(b'\x00'*4096)
            (folder/'SHA256SUMS').write_text(''.join(f'{archive.sha(p)}  {p.name}\n' for p in sorted(folder.iterdir())))
            a=root/'a.tar.gz';b=root/'b.tar.gz';archive.pack(folder,a);archive.pack(folder,b)
            self.assertEqual(a.read_bytes(),b.read_bytes());archive.extract(a,root/'extracted')
            self.assertEqual((root/'extracted/libtdjson').read_bytes(),lib.read_bytes())
            result=size.measure(lib);self.assertEqual(result['uncompressed_bytes'],4096);self.assertLess(result['gzip9_bytes'],4096)
    def test_modified_archive_rejected_before_extract(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=pathlib.Path(tmp);folder=root/'source';folder.mkdir();(folder/'manifest.json').write_text('{}');(folder/'SHA256SUMS').write_text('')
            a=root/'a.tar.gz';archive.pack(folder,a);a.write_bytes(a.read_bytes()+b'x')
            with self.assertRaises(SystemExit):archive.extract(a,root/'out')
            self.assertFalse((root/'out').exists())
    def test_checksum_manifest_cannot_read_outside_archive(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=pathlib.Path(tmp);folder=root/'source';folder.mkdir()
            (folder/'manifest.json').write_text('{}')
            (folder/'SHA256SUMS').write_text('0'*64+'  ../external\n')
            a=root/'a.tar.gz';archive.pack(folder,a)
            with self.assertRaises(SystemExit):archive.extract(a,root/'out')
    def test_traversal_rejected_even_with_matching_archive_digest(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=pathlib.Path(tmp);a=root/'a.tar.gz'
            with tarfile.open(a,'w:gz') as tar:
                entry=tarfile.TarInfo('../escape');entry.size=1
                tar.addfile(entry,io.BytesIO(b'x'))
            a.with_suffix('.gz.json').write_text(json.dumps({'archive':a.name,'sha256':archive.sha(a),'compressed_archive_bytes':a.stat().st_size,'uncompressed_file_bytes':1}))
            with self.assertRaises(SystemExit):archive.extract(a,root/'out')
            self.assertFalse((root/'escape').exists())
if __name__=='__main__':unittest.main()
