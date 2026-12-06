"""Tests of in_local_storage.py on made-up webview profiles: python -m unittest discover -s app/scripts"""
import shutil
import tempfile
import unittest
from pathlib import Path

from in_local_storage import holds


class InLocalStorageTest(unittest.TestCase):
    def setUp(self):
        self.profile = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.profile)

    def put(self, path, data):
        f = self.profile / path
        f.parent.mkdir(parents=True, exist_ok=True)
        f.write_bytes(data)

    def test_webview2_and_webkitgtk_storage(self):
        self.put('EBWebView/Default/Local Storage/leveldb/000003.log', b'\x01{"key":"C:\\\\x\\\\lumen-drift-1.mncf"}')
        self.put('localstorage/tauri_localhost_0.localstorage', '{"key":"/x/night-tide-2.mncf"}'.encode('utf-16-le'))
        self.assertTrue(holds(self.profile, 'lumen-drift-1.mncf'))
        self.assertTrue(holds(self.profile, 'night-tide-2.mncf'))
        self.assertFalse(holds(self.profile, 'other-3.mncf'))

    def test_a_cache_does_not_count(self):
        self.put('EBWebView/Default/Cache/Cache_Data/data_1', b'lumen-drift-1.mncf')
        self.assertFalse(holds(self.profile, 'lumen-drift-1.mncf'))

    def test_no_profile_yet(self):
        self.assertFalse(holds(self.profile / 'missing', 'lumen-drift-1.mncf'))


if __name__ == '__main__':
    unittest.main()
