#!/usr/bin/env python3
# Copyright © The Daybrite Project
# SPDX-License-Identifier: GPL-2.0-or-later
"""Check a UIKit → Material → fresh UIKit WebDAV round trip using three in-memory libraries."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
from uuid import uuid4


def step(action, **values):
    return {action: values}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ios", required=True, help="iOS simulator UUID")
    parser.add_argument("--android", required=True, help="Android emulator serial")
    parser.add_argument("--cli", default="day")
    parser.add_argument("--skip-build", action="store_true")
    args = parser.parse_args()
    server = os.environ["DAY_PLAN_TEST_DAV_URL"]
    user = os.environ["DAY_PLAN_TEST_DAV_USER"]
    password = os.environ["DAY_PLAN_TEST_DAV_PASSWORD"]
    title = f"Planner device fixture {uuid4().hex}"
    ios = ["-t", "ios-uikit", "--ios-simulator", args.ios]
    android = ["-t", "android-material", "--android-device", args.android]
    settle = step("pause", secs=0.65)
    synced = step("assert_text", id="sync_status", key="synced")
    connect = [
        step("navigate", route="servers"), settle,
        step("input", id="dav_endpoint", text=server),
        step("input", id="dav_folder", text=""),
        step("input", id="dav_username", text=user),
        step("input", id="dav_password", text=password),
        step("tap", id="dav_connect"), step("wait_for", id="sync_status", timeout_secs=60), synced,
    ]
    lookup = [
        step("navigate", route="inbox"), settle,
        step("input", id="quick_find", text=title),
        step("select", id="item_list", index=0),
        step("assert_text", id="item_title", text=title),
    ]
    send = [
        step("navigate", route="inbox"), settle, step("tap", id="quick_add"),
        step("input", id="quick_capture", text=title),
        step("input", id="capture_notes", text="Written on UIKit"),
        step("input", id="capture_steps", text="Check the reading"),
        step("tap", id="capture"), settle, *connect,
    ]
    edit = [
        *connect, *lookup, step("assert_text", id="item_body", text="Written on UIKit"),
        step("input", id="item_body", text="Edited on Material"),
        step("toggle", id="item_done", value=True),
        step("navigate", route="inbox"), step("wait_for", id="planner_refresh"),
        step("toggle", id="planner_refresh", value=True),
        step("navigate", route="servers"), settle, step("wait_for", id="sync_status", timeout_secs=60), synced,
    ]
    verify = [
        *connect, *lookup, step("assert_text", id="item_body", text="Edited on Material"),
        step("assert_value", id="item_done", value=True),
    ]
    with tempfile.TemporaryDirectory(prefix="day-plan-dav-") as tmp:
        for index, (device, flow) in enumerate(((ios, send), (android, edit), (ios, verify))):
            script = Path(tmp) / f"replica-{index}.yaml"
            script.write_text(json.dumps({"flow": [step("wait_for", id="nav"), *flow]}))
            command = [args.cli, "launch", *device, "--env", "DAY_PLAN_WALKTHROUGH=1", "--script", str(script)]
            if args.skip_build or index == 2:
                command.append("--skip-build")
            subprocess.run(command, check=True, env={**os.environ, "ANDROID_SERIAL": args.android})


if __name__ == "__main__":
    main()
