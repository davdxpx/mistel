"""Tests of version.py on a copy of the app's version files: python -m unittest discover -s app/scripts"""
import shutil
import tempfile
import unittest
from pathlib import Path

import version

FILES = ['Cargo.toml', 'Cargo.lock']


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
        lock = self.app / 'Cargo.lock'
        cur = version.version(self.app)
        lock.write_text(
            lock.read_text(encoding='utf-8').replace(
                f'name = "mistel-app"\nversion = "{cur}"',
                'name = "mistel-app"\nversion = "0.0.1"',
                1,
            ),
            encoding='utf-8',
            newline='\n',
        )
        found = version.check('app-v0.0.1', self.app)
        self.assertEqual(len(found), 2, found)
        self.assertIn('Cargo.lock mistel-app says 0.0.1', found[0])
        self.assertIn('the tag app-v0.0.1', found[1])

    def test_set_refuses_what_is_not_a_version(self):
        with self.assertRaises(SystemExit):
            version.set_version('v1.2', self.app)


if __name__ == '__main__':
    unittest.main()
