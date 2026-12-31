import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).parent
sys.path.insert(0, str(HERE))
import updater_manifest  # noqa: E402

TAG = "v1.2.3"
REPO = "owner/repo"
BASE = f"https://github.com/{REPO}/releases/download/{TAG}/"
FILES = {
    "IronDrive_1.2.3_x64-setup.exe": "sig-nsis",
    "IronDrive_1.2.3_amd64.AppImage": "sig-appimage",
    "IronDrive_1.2.3_amd64.deb": "sig-deb",
    "IronDrive-1.2.3-1.x86_64.rpm": "sig-rpm",
}


def populate(dist, skip=()):
    for name, sig in FILES.items():
        if name in skip:
            continue
        (Path(dist) / name).write_bytes(b"x")
        (Path(dist) / (name + ".sig")).write_text(sig + "\n")


class ManifestTest(unittest.TestCase):
    def test_every_kind_of_install_gets_its_own_file(self):
        with tempfile.TemporaryDirectory() as dist:
            populate(dist)
            platforms = updater_manifest.build(dist, TAG, REPO)["platforms"]
        self.assertEqual(platforms["linux-x86_64-deb"], {"url": BASE + "IronDrive_1.2.3_amd64.deb", "signature": "sig-deb"})
        self.assertEqual(platforms["linux-x86_64-rpm"], {"url": BASE + "IronDrive-1.2.3-1.x86_64.rpm", "signature": "sig-rpm"})
        self.assertEqual(platforms["linux-x86_64-appimage"]["url"], BASE + "IronDrive_1.2.3_amd64.AppImage")
        self.assertEqual(platforms["windows-x86_64-nsis"]["url"], BASE + "IronDrive_1.2.3_x64-setup.exe")

    def test_the_generic_entries_stay_the_appimage_and_the_installer(self):
        with tempfile.TemporaryDirectory() as dist:
            populate(dist)
            platforms = updater_manifest.build(dist, TAG, REPO)["platforms"]
        self.assertEqual(platforms["linux-x86_64"], platforms["linux-x86_64-appimage"])
        self.assertEqual(platforms["windows-x86_64"], platforms["windows-x86_64-nsis"])

    def test_an_unsigned_package_is_left_out(self):
        with tempfile.TemporaryDirectory() as dist:
            populate(dist)
            os.remove(Path(dist) / "IronDrive_1.2.3_amd64.deb.sig")
            platforms = updater_manifest.build(dist, TAG, REPO)["platforms"]
        self.assertNotIn("linux-x86_64-deb", platforms)
        self.assertIn("linux-x86_64-rpm", platforms)

    def test_a_release_without_windows_still_updates_linux(self):
        with tempfile.TemporaryDirectory() as dist:
            populate(dist, skip=("IronDrive_1.2.3_x64-setup.exe",))
            platforms = updater_manifest.build(dist, TAG, REPO)["platforms"]
        self.assertNotIn("windows-x86_64", platforms)
        self.assertIn("linux-x86_64-deb", platforms)

    def test_the_appimage_is_required(self):
        with tempfile.TemporaryDirectory() as dist:
            populate(dist, skip=("IronDrive_1.2.3_amd64.AppImage",))
            with self.assertRaises(SystemExit):
                updater_manifest.build(dist, TAG, REPO)

    def test_command_line_writes_latest_json(self):
        with tempfile.TemporaryDirectory() as dist:
            populate(dist)
            subprocess.run([sys.executable, str(HERE / "updater_manifest.py"), dist, "v1.2.3-rc.1", REPO], check=True, capture_output=True)
            manifest = json.loads((Path(dist) / "latest.json").read_text())
        self.assertEqual(manifest["version"], "1.2.3-rc.1")
        self.assertEqual(
            sorted(manifest["platforms"]),
            ["linux-x86_64", "linux-x86_64-appimage", "linux-x86_64-deb", "linux-x86_64-rpm", "windows-x86_64", "windows-x86_64-nsis"],
        )


if __name__ == "__main__":
    unittest.main()
