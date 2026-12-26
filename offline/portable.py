"""Start the bundled Strata server without consulting the user's installed components."""
import os
from pathlib import Path
import runpy
import sys

root = Path(__file__).resolve().parent
os.environ["STRATA_COMPONENTS_DIR"] = str(root / "components")
sys.path.insert(0, str(root))
runpy.run_module("serve.server", run_name="__main__", alter_sys=True)
