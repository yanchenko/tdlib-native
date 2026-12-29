#!/usr/bin/env python3
"""Fail-closed guard for the single historical rehearsal push, not a release."""
import argparse
import json
import os
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parent.parent
REPOSITORY = "yanchenko/tdlib-native"
REF = "refs/heads/rehearsal/tdlib-1.8.72-base"
BEFORE = "80f64ae1c2a05c7691e01835b316197a69de7a89"
MARKER = ".github/rehearsal/tdlib-1.8.72-to-1.8.73.trigger"
MARKER_TEXT = (
    "TDLib historical rehearsal only\n"
    "base: rehearsal/tdlib-1.8.72-base\n"
    f"before: {BEFORE}\n"
    "expected: 1.8.73 61f2c63ee8aa0020f00d1d937b3eefb47a466767\n"
    "No main merge or crate publication.\n"
)
OLD_PIN = {
    "version": "1.8.72",
    "commit": "13dc0eb1222c037858df722cb0141ec436bb23b2",
    "schema_sha256": "501957e20ef55681d9eee475d531fab05d4ad54b974d5e6187f26aa82e02e06c",
    "license_sha256": "c9bff75738922193e67fa726fa225535870d2aa1059f91452c411736284ad566",
}
EXPECTED_OUTPUT = (
    "changed=true\n"
    "version=1.8.73\n"
    "commit=61f2c63ee8aa0020f00d1d937b3eefb47a466767\n"
    "schema_sha256=e5ed1166212d392919ea4832de240484dd80b3c36324044abfd27b9863e716b9\n"
)

def verify_before(event, env, pin, marker):
    sha = env.get("GITHUB_SHA", "")
    if not (
        env.get("GITHUB_EVENT_NAME") == "push"
        and env.get("GITHUB_REPOSITORY") == REPOSITORY
        and env.get("GITHUB_REF") == REF
        and event.get("repository", {}).get("full_name") == REPOSITORY
        and event.get("ref") == REF
        and event.get("before") == BEFORE
        and re.fullmatch(r"[0-9a-f]{40}", sha)
        and sha not in (BEFORE, "0" * 40)
        and event.get("after") == sha
        and event.get("forced") is False
        and event.get("created") is False
        and event.get("deleted") is False
        and pin == OLD_PIN
        and marker == MARKER_TEXT
    ):
        raise ValueError("not the exact authorized historical rehearsal push")

def verify_after(output):
    if output != EXPECTED_OUTPUT:
        raise ValueError("official discovery no longer matches exact rehearsal target")

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("phase", choices=("before", "after"))
    args = parser.parse_args()
    if args.phase == "before":
        event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text())
        pin = json.loads((ROOT / "schema/pin.json").read_text())
        verify_before(event, os.environ, pin, (ROOT / MARKER).read_text())
    else:
        verify_after(Path(os.environ["GITHUB_OUTPUT"]).read_text())
    print(f"historical rehearsal {args.phase} guard passed")

if __name__ == "__main__":
    main()
