"""
Packaging Guard
Every Python file that ships inside the installer must be compilable. v1.1.0 went
out with a NUL-filled ``__init__.py`` that broke every Office conversion.
"""

import os
import unittest

from tests import ENGINE_ROOT


class TestShippedSources(unittest.TestCase):

    def test_every_shipped_python_file_compiles(self):
        checked = 0
        for folder, _dirs, files in os.walk(ENGINE_ROOT):
            for name in files:
                if not name.endswith(".py"):
                    continue
                path = os.path.join(folder, name)
                with self.subTest(path=path):
                    with open(path, "rb") as f:
                        source = f.read()
                    self.assertNotIn(b"\x00", source, "file contains NUL bytes")
                    compile(source, path, "exec")
                checked += 1
        self.assertGreater(checked, 10)


if __name__ == "__main__":
    unittest.main()
