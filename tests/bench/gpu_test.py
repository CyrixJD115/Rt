"""Check GPU evidence parsing without needing a compositor or GPU."""
from argparse import Namespace
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from gpu import evidence, run


DISPLAY = "width: 1024 px, height: 768 px, refresh: 120.000 Hz,\n    flags: current"
SCENE = """qt.scenegraph.general: Animation Driver: using vsync: 8.33 ms
qt.rhi.general: OpenGL VENDOR: Intel RENDERER: Mesa Intel(R) Graphics VERSION: 4.6 Mesa
"""


class Evidence(unittest.TestCase):
    def test_verified_runs(self):
        info = evidence({"graphics_api": 3}, DISPLAY, SCENE * 2, 120, 2)
        self.assertEqual(info["virtual_hz"], 120)
        self.assertEqual(info["qt_vsync_ms"], 8.33)
        self.assertEqual(info["renderer"], "Mesa Intel(R) Graphics")

    def test_rejects_mismatches_and_software_fallback(self):
        for api, display, scene in (
            (1, DISPLAY, SCENE),
            (3, DISPLAY.replace("120.", "60."), SCENE),
            (3, DISPLAY, SCENE.replace("8.33", "16.67")),
            (3, DISPLAY, SCENE.replace("Intel(R) Graphics", "llvmpipe")),
            (3, DISPLAY, ""),
        ):
            with self.subTest(api=api, display=display, scene=scene), self.assertRaises(ValueError):
                evidence({"graphics_api": api}, display, scene, 120, 1)

    def test_rejects_mixed_or_unreported_drivers(self):
        for log in (SCENE + SCENE.replace("Intel", "Other"), SCENE):
            with self.assertRaises(ValueError):
                evidence({"graphics_api": 3}, DISPLAY, log, 120, 2)

    @patch("gpu.subprocess.run")
    def test_successful_compositor_does_not_hide_failed_child(self, launch):
        launch.return_value.returncode = 0
        launch.return_value.stdout = ""
        args = Namespace(program=Path("rt-bench"), hz=120, repeat=2, scroll="edits")
        with tempfile.TemporaryDirectory() as directory:
            tmp = Path(directory)
            (tmp / "report").write_text("failed benchmark check")
            with self.assertRaisesRegex(ValueError, "failed benchmark check"):
                run(args, tmp)
        self.assertEqual(launch.call_args.args[0][-4:], ["--repeat", "2", "--scroll", "edits"])


if __name__ == "__main__":
    unittest.main()
