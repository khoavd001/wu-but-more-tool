import os
import sys

sys.path.insert(0, os.path.dirname(__file__))

import color_dap

saved = ""
if os.path.isfile(color_dap.URI_FILE):
    saved = open(color_dap.URI_FILE, encoding="utf-8").read().strip()
color_dap.show_panel(saved)
