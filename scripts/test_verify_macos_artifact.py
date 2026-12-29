"""Synthetic Mach-O inspection tests: actual native artifact is CI-only."""
import importlib.util, pathlib, unittest
from unittest.mock import patch, Mock
spec=importlib.util.spec_from_file_location('verify',pathlib.Path(__file__).with_name('verify-macos-artifact.py'))
verify=importlib.util.module_from_spec(spec);spec.loader.exec_module(verify)
def outputs(arch='arm64',minos='15.0',dep='/usr/lib/libSystem.B.dylib',platform='MACOS'):
    return [arch, f'Load command\n platform {platform}\n minos {minos}\n sdk 15.5',f'libtdjson.dylib:\n @rpath/libtdjson.dylib (compatibility version 1.0.0)\n {dep} (compatibility version 1.0.0)']
class Tests(unittest.TestCase):
    def test_system_only(self):
        with patch.object(verify.subprocess,'check_output',side_effect=outputs()), patch.object(verify.subprocess,'run',return_value=Mock(stderr='Signature=adhoc\nTeamIdentifier=not set\n')) as signature:
            info=verify.inspect_binary(pathlib.Path('synthetic.dylib'))
            self.assertEqual(info['architecture'],'arm64')
            self.assertEqual(info['minimum_macos'],'15.0')
            self.assertEqual(signature.call_count,2)
    def test_reject_wrong_arch_minos_or_external_library(self):
        for result in (outputs(arch='x86_64'),outputs(platform='IOS'),outputs(minos='16.0'),outputs(dep='/opt/homebrew/lib/libssl.3.dylib')):
            with self.subTest(result=result), patch.object(verify.subprocess,'check_output',side_effect=result), patch.object(verify.subprocess,'run'):
                with self.assertRaises(SystemExit):verify.inspect_binary(pathlib.Path('synthetic.dylib'))
    def test_reject_non_adhoc_signature(self):
        with patch.object(verify.subprocess,'check_output',side_effect=outputs()), patch.object(verify.subprocess,'run',return_value=Mock(stderr='TeamIdentifier=ABC')):
            with self.assertRaises(SystemExit):verify.inspect_binary(pathlib.Path('synthetic.dylib'))
if __name__=='__main__':unittest.main()
