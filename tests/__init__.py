"""PDFKit conversion engine tests.

The engine has a single source of truth: ``src-tauri/scripts/python_engine``,
the exact folder that ships inside the installer.
Run from the repository root:  python -m unittest discover -s tests -t .
"""

import os
import sys

ENGINE_ROOT = os.path.join(
    os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "src-tauri", "scripts"
)
if ENGINE_ROOT not in sys.path:
    sys.path.insert(0, ENGINE_ROOT)
