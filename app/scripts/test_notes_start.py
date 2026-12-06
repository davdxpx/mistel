"""Tests of notes-start.sh on a made-up repository with app tags: python -m unittest discover -s app/scripts"""
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / 'notes-start.sh'
TAGS = ['app-v0.1.0', 'app-v0.2.0-rc.1', 'app-v0.2.0-rc.2', 'app-v0.2.0', 'app-v0.10.0', 'format-v1.0.0']


@unittest.skipUnless(shutil.which('sh') and shutil.which('git'), 'needs sh and git')
class NotesStartTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.repo = tempfile.mkdtemp()
        # Never a GIT_DIR or GIT_WORK_TREE from outside: git must work on the made-up repository only.
        cls.env = {k: v for k, v in os.environ.items() if not k.startswith('GIT_')}
        git = ['git', '-c', 'user.name=test', '-c', 'user.email=test@example.invalid']
        cls.run_in([*git, 'init', '-q'])
        cls.run_in([*git, 'commit', '-q', '--allow-empty', '-m', 'test'])
        for t in TAGS:
            cls.run_in([*git, 'tag', t])

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.repo, ignore_errors=True)

    @classmethod
    def run_in(cls, args):
        return subprocess.run(args, cwd=cls.repo, env=cls.env, check=True, capture_output=True, text=True).stdout.strip()

    def start(self, tag):
        return self.run_in(['sh', str(SCRIPT), tag])

    def test_the_first_release_has_no_start(self):
        self.assertEqual(self.start('app-v0.1.0'), '')

    def test_a_pre_release_starts_at_the_tag_below(self):
        self.assertEqual(self.start('app-v0.2.0-rc.1'), 'app-v0.1.0')
        self.assertEqual(self.start('app-v0.2.0-rc.2'), 'app-v0.2.0-rc.1')

    def test_a_version_comes_after_its_pre_releases_and_starts_at_the_last_version(self):
        self.assertEqual(self.start('app-v0.2.0'), 'app-v0.1.0')

    def test_numbers_sort_as_numbers(self):
        self.assertEqual(self.start('app-v0.10.0'), 'app-v0.2.0')


if __name__ == '__main__':
    unittest.main()
