"""Tests of update_manifest.py on made-up installer files: python -m unittest discover -s app/scripts"""
import tempfile
import unittest
from pathlib import Path

from update_manifest import manifest

NAMES = ['Mistel_0.2.0_x64-setup.exe', 'Mistel_0.2.0_x64_en-US.msi', 'Mistel_0.2.0_amd64.AppImage',
         'Mistel_0.2.0_amd64.deb', 'Mistel-0.2.0-1.x86_64.rpm']


class ManifestTest(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.folder = Path(self.dir.name)
        for n in NAMES:
            (self.folder / n).write_bytes(b'made-up installer')
        (self.folder / 'SHA256SUMS').write_text('made-up sums\n')

    def sign(self, names):
        for n in names:
            (self.folder / (n + '.sig')).write_text(f'signature of {n}\n')

    def test_off_without_signatures(self):
        self.assertIsNone(manifest(self.folder, 'app-v0.2.0', 'someone/mistel', 'now'))

    def test_every_installer_kind_and_one_per_system(self):
        self.sign(NAMES)
        m = manifest(self.folder, 'app-v0.2.0', 'someone/mistel', '2026-12-06T12:00:00Z')
        self.assertEqual(m['version'], '0.2.0')
        self.assertEqual(sorted(m['platforms']), [
            'linux-x86_64', 'linux-x86_64-appimage', 'linux-x86_64-deb', 'linux-x86_64-rpm',
            'windows-x86_64', 'windows-x86_64-msi', 'windows-x86_64-nsis'])
        nsis = m['platforms']['windows-x86_64-nsis']
        self.assertEqual(nsis['signature'], 'signature of Mistel_0.2.0_x64-setup.exe')
        self.assertEqual(nsis['url'], 'https://github.com/someone/mistel/releases/download/app-v0.2.0/Mistel_0.2.0_x64-setup.exe')
        self.assertEqual(m['platforms']['windows-x86_64'], nsis)
        self.assertEqual(m['platforms']['linux-x86_64'], m['platforms']['linux-x86_64-appimage'])

    def test_refuses_a_release_signed_in_part(self):
        self.sign(NAMES[:2])
        with self.assertRaises(SystemExit) as e:
            manifest(self.folder, 'app-v0.2.0', 'someone/mistel', 'now')
        self.assertIn('Mistel_0.2.0_amd64.deb', str(e.exception))

    def test_ignores_cli_archives(self):
        (self.folder / 'mistel-0.2.0-windows-x86_64.zip').write_bytes(b'zip')
        (self.folder / 'mistel-0.2.0-linux-x86_64.tar.gz').write_bytes(b'tar.gz')
        self.sign(NAMES)
        m = manifest(self.folder, 'app-v0.2.0', 'someone/mistel', '2026-12-06T12:00:00Z')
        self.assertEqual(sorted(m['platforms']), [
            'linux-x86_64', 'linux-x86_64-appimage', 'linux-x86_64-deb', 'linux-x86_64-rpm',
            'windows-x86_64', 'windows-x86_64-msi', 'windows-x86_64-nsis'])

    def test_native_gpui_setup_and_deb_populate_plain_targets(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        f = Path(d.name)
        native_files = [
            'Mistel_0.3.0_x64-setup.exe',
            'Mistel_0.3.0_x64-portable.zip',
            'Mistel_0.3.0_amd64.deb',
            'Mistel_0.3.0-linux-x86_64.tar.gz',
        ]
        for name in native_files + ['mistel-0.3.0-windows-x86_64.zip', 'mistel-0.3.0-linux-x86_64.tar.gz']:
            (f / name).write_bytes(b'data')
        for name in native_files:
            (f / f'{name}.sig').write_text(f'sig:{name}\n')
        m = manifest(f, 'app-v0.3.0', 'davdxpx/mistel', '2026-12-15T10:00:00Z')
        self.assertEqual(m['version'], '0.3.0')
        self.assertEqual(m['platforms']['windows-x86_64'], m['platforms']['windows-x86_64-nsis'])
        self.assertEqual(m['platforms']['linux-x86_64'], m['platforms']['linux-x86_64-deb'])
        self.assertNotIn('mistel-0.3.0-windows-x86_64.zip', str(m))


if __name__ == '__main__':
    unittest.main()
