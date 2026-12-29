import importlib.util,pathlib,unittest
from unittest.mock import patch
spec=importlib.util.spec_from_file_location('linux',pathlib.Path(__file__).with_name('linux-artifact.py'))
linux=importlib.util.module_from_spec(spec);spec.loader.exec_module(linux)
class Tests(unittest.TestCase):
    @patch.object(linux.platform,'system',return_value='Linux')
    @patch.object(linux.platform,'machine',return_value='x86_64')
    def test_expected_system_runtime(self,*_):
        with patch.object(linux,'run',side_effect=['Machine: Advanced Micro Devices X86-64','(NEEDED) Shared library: [libcrypto.so.3]','GLIBC_2.34 GLIBC_2.39']):
            info=linux.elf(pathlib.Path('synthetic.so'))
            self.assertEqual(info['system_dependencies'],['libcrypto.so.3'])
            self.assertEqual(info['required_symbol_versions'],['GLIBC_2.34','GLIBC_2.39'])
    @patch.object(linux.platform,'system',return_value='Linux')
    @patch.object(linux.platform,'machine',return_value='x86_64')
    def test_external_runtime_and_search_path_rejected(self,*_):
        for dynamic in ['(NEEDED) Shared library: [libunknown.so]','(NEEDED) Shared library: [libc.so.6]\n(RUNPATH) /tmp']:
            with self.subTest(dynamic=dynamic),patch.object(linux,'run',side_effect=['Machine: Advanced Micro Devices X86-64',dynamic]):
                with self.assertRaises(SystemExit):linux.elf(pathlib.Path('synthetic.so'))
if __name__=='__main__':unittest.main()
