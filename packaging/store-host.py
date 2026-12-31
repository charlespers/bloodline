#!/usr/bin/env python3
"""Linux Chrome Web Store users only. Never grant access to a caller-supplied ID."""
import json
import os
import re
import shutil
import sys
from pathlib import Path

# Pin the item ID from the first dashboard draft here before offering this channel.
item = ""
if not re.fullmatch("[a-p]{32}", item):
    sys.exit("There is no store listing yet. Use bloodline setup instead.")
program = shutil.which("bloodline")
if not program or not os.path.isabs(program) or sys.platform != "linux":
    sys.exit("Install bloodline on Linux first. Check your PATH.")
config = Path(os.getenv("XDG_CONFIG_HOME") or Path.home() / ".config")
host = config / "google-chrome/NativeMessagingHosts/io.bloodline.json"
host.parent.mkdir(parents=True, exist_ok=True)
try:
    with host.open("x") as file:
        json.dump(dict(name="io.bloodline", description="bloodline", type="stdio",
                       path=program, allowed_origins=[f"chrome-extension://{item}/"]), file)
except FileExistsError:
    sys.exit(f"Already set up. Check {host} before switching channels.")
print("Open the extension in Chrome.")
