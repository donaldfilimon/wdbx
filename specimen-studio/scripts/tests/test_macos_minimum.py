"""Exercise the Mac seal guard without requiring Apple tools on other hosts."""
import importlib.util
from pathlib import Path
import plistlib
import tempfile
import unittest
from unittest.mock import patch


SPEC = importlib.util.spec_from_file_location(
    'macos_minimum', Path(__file__).resolve().parents[1] / 'macos_minimum.py',
)
mac = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(mac)

HEADER = """Mach header
MH_MAGIC_64 ARM64 ALL 0x00 EXECUTE 20 2072 NOUNDEFS
Load command 0
      cmd LC_BUILD_VERSION
  cmdsize 32
 platform MACOS
    minos 14.0
      sdk 27.3
"""


class MinimumTests(unittest.TestCase):
    def test_reads_deployment_instead_of_sdk(self):
        self.assertEqual(mac.slice_minimum(HEADER), '14.0')
        legacy = HEADER.replace('LC_BUILD_VERSION', 'LC_VERSION_MIN_MACOSX')
        self.assertEqual(mac.slice_minimum(legacy.replace('minos', 'version')), '14.0')
        for invalid in ('', HEADER + HEADER, HEADER.replace('MACOS', 'IOS'),
                        HEADER.replace('EXECUTE', 'DYLIB'), HEADER.replace('minos', 'other'),
                        HEADER.replace('14.0', 'unknown')):
            with self.subTest(header=invalid), self.assertRaises(ValueError):
                mac.slice_minimum(invalid)

    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.app = Path(directory.name) / 'Fixture.app'
        self.plist = self.app / 'Contents/Info.plist'
        self.plist.parent.mkdir(parents=True)
        self.info = {'CFBundleExecutable': 'wdbx-studio-desktop',
                     'CFBundleIdentifier': 'fixture', 'LSMinimumSystemVersion': '12.0'}
        self.plist.write_bytes(plistlib.dumps(self.info))
        self.slices = {'wdbx-studio-desktop': {'arm64': '12.0'},
                       'llama-server': {'arm64': '14.0'},
                       'sd-cli': {'arm64': '14.0.0'}}
        mock = patch.object(mac, 'inspect_executable', lambda path: self.slices[path.name])
        mock.start()
        self.addCleanup(mock.stop)

    def test_read_only_refuses_until_explicitly_staged_at_helper_minimum(self):
        before = self.plist.read_bytes()
        with self.assertRaisesRegex(ValueError, 'llama-server'):
            mac.check_app(self.app)
        self.assertEqual(self.plist.read_bytes(), before)
        result = mac.check_app(self.app, staged_target='14.0')
        self.assertEqual(mac.check_app(self.app), result)
        self.assertEqual(plistlib.loads(self.plist.read_bytes()),
                         {**self.info, 'LSMinimumSystemVersion': '14.0'})
        with self.assertRaisesRegex(ValueError, 'cannot lower'):
            mac.check_app(self.app, staged_target='12.0')

    def test_each_later_executable_stops_before_any_plist_write(self):
        before = self.plist.read_bytes()
        for name, slices in self.slices.items():
            with self.subTest(name=name), patch.dict(slices, arm64='27.3'):
                with self.assertRaisesRegex(ValueError, name):
                    mac.check_app(self.app, staged_target='14.0')
                self.assertEqual(self.plist.read_bytes(), before)

    def test_all_app_architectures_require_both_helpers(self):
        self.slices['wdbx-studio-desktop']['x86_64'] = '12.0'
        with self.assertRaisesRegex(ValueError, 'missing architectures'):
            mac.check_app(self.app, staged_target='14.0')
        self.slices['llama-server']['x86_64'] = '14.0'
        self.slices['sd-cli']['x86_64'] = '14.0.1'
        with self.assertRaisesRegex(ValueError, 'sd-cli .*x86_64'):
            mac.check_app(self.app, staged_target='14.0')
        self.slices['sd-cli']['x86_64'] = '13.3'
        self.assertEqual(mac.check_app(self.app, staged_target='14.0')['minimum'], '14.0')


if __name__ == '__main__':
    unittest.main()
