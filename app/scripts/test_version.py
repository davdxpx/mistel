"""Tests of version.py on a copy of the app's version files: python -m unittest discover -s app/scripts"""
import shutil
import tempfile
import unittest
from pathlib import Path

import version

FILES = ['Cargo.toml', 'Cargo.lock', 'package.json', 'package-lock.json', 'src-tauri/tauri.conf.json']


class VersionTest(unittest.TestCase):
    def setUp(self):
        self.app = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.app)
        for f in FILES:
            (self.app / f).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(version.APP / f, self.app / f)

    def test_the_repository_agrees(self):
        self.assertEqual(version.check(app=version.APP), [])

    def test_set_writes_every_copy_and_nothing_else(self):
        before = {f: (self.app / f).read_text(encoding='utf-8') for f in FILES}
        old = version.version(self.app)
        version.set_version('9.8.7-rc.1', self.app)
        self.assertEqual(version.version(self.app), '9.8.7-rc.1')
        self.assertEqual(version.check('app-v9.8.7-rc.1', self.app), [])
        version.set_version(old, self.app)
        after = {f: (self.app / f).read_text(encoding='utf-8') for f in FILES}
        self.assertEqual(after, before)

    def test_a_copy_that_differs_and_a_wrong_tag_are_named(self):
        pkg = self.app / 'package.json'
        pkg.write_text(pkg.read_text(encoding='utf-8').replace(f'"version": "{version.version(self.app)}"', '"version": "0.0.1"'),
                       encoding='utf-8', newline='\n')
        found = version.check('app-v0.0.1', self.app)
        self.assertEqual(len(found), 2, found)
        self.assertIn('package.json says 0.0.1', found[0])
        self.assertIn('the tag app-v0.0.1', found[1])

    def test_a_version_in_tauri_conf_is_a_second_source(self):
        conf = self.app / 'src-tauri' / 'tauri.conf.json'
        conf.write_text(conf.read_text(encoding='utf-8').replace('"productName"', '"version": "0.0.2",\n  "productName"'),
                        encoding='utf-8', newline='\n')
        self.assertEqual(len(version.check(app=self.app)), 1)

    def test_set_refuses_what_is_not_a_version(self):
        with self.assertRaises(SystemExit):
            version.set_version('v1.2', self.app)


if __name__ == '__main__':
    unittest.main()
