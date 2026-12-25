#!/usr/bin/env python3
"""Fail if the browser policy no longer keeps agents out of the browser's own UI."""
import json
import pathlib
import sys

policy = json.loads((pathlib.Path(__file__).parent.parent / "docker/chromium-policy.json").read_text())
blocked = {"file://*", "javascript://*", "view-source:*", "chrome://*", "devtools://*",
           "chrome-untrusted://*"}
expected = {"AllowFileSelectionDialogs": False, "PasswordManagerEnabled": False,
            "IncognitoModeAvailability": 1, "BrowserGuestModeEnabled": False,
            "ExtensionInstallBlocklist": ["*"], "NativeMessagingBlocklist": ["*"]}
# DeveloperToolsAvailability=2 also refuses the CDP pipe the daemon drives.
missing = sorted(blocked - set(policy.get("URLBlocklist", [])))
missing += [key for key, value in expected.items() if policy.get(key) != value]
if missing:
    sys.exit(f"browser policy is missing: {missing}")
print("browser policy ok")
