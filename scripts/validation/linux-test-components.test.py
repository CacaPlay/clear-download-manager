import hashlib
import importlib.util
import pathlib
import tempfile
import unittest
import zipfile

path = pathlib.Path(__file__).parents[1] / 'package-linux-test-components.py'
spec = importlib.util.spec_from_file_location('packager', path)
packager = importlib.util.module_from_spec(spec)
spec.loader.exec_module(packager)


class LinuxTestComponents(unittest.TestCase):
    def test_pins_match_zip_and_native_inventory(self):
        sample = b'\x7fELF\x02\x01\x01' + bytes(9) + b'\x03\x00\x3e\x00' + bytes(44)
        with tempfile.TemporaryDirectory() as root:
            root = pathlib.Path(root)
            engine = root / 'cdm-torrent-engine'
            engine.write_bytes(sample)
            result = packager.package(root, root / 'out', 'torrent-engine', {
                'libtorrent': '2.1.3'
            })
            artifact = next((root / 'out').glob('*.cdmcomponent'))
            self.assertEqual(result['package_sha256'], hashlib.sha256(artifact.read_bytes()).hexdigest())
            with zipfile.ZipFile(artifact) as package:
                self.assertEqual(package.namelist(), ['component.json', engine.name])
                self.assertEqual(package.read(engine.name), sample)
            self.assertEqual(result['manifest']['files'][0]['sha256'], hashlib.sha256(sample).hexdigest())
            engine.write_bytes(b'MZ' + bytes(62))
            with self.assertRaisesRegex(ValueError, 'ELF'):
                packager.package(root, root / 'out', 'torrent-engine', {'libtorrent': '2.1.3'})
            self.assertEqual(len(list((root / 'out').iterdir())), 1)

if __name__ == '__main__':
    unittest.main()
