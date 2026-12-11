#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Check the app-owned locale declarations and store fields that allow fallback."""

import json
import plistlib
import sys
import tomllib
from pathlib import Path
from xml.etree import ElementTree

ROOT = Path(__file__).resolve().parents[1]
CATALOGS = ROOT / "resource/locales"
STORE_FIELDS = ("subtitle", "short", "description", "keywords", "release-notes", "promo")


def main():
    languages = {path.name for path in CATALOGS.iterdir() if path.is_dir()}
    apple_languages = {"zh-Hans" if tag == "zh-CN" else tag for tag in languages}
    store = tomllib.loads((ROOT / "store/storefront.toml").read_text())["storefront"]["metadata"]
    website = tomllib.loads((ROOT / "website/site.toml").read_text())
    android = ElementTree.parse(ROOT / "platform/android/res/xml/planner_locales.xml")
    mac = plistlib.loads((ROOT / "platform/macos/Runner/Info.plist").read_bytes())
    ios = json.loads((ROOT / "platform/ios/Runner/InfoPlist.xcstrings").read_text())
    prompts = ios["strings"]["NSFaceIDUsageDescription"]["localizations"]

    errors = []
    for name, actual, expected in (
        ("website", set(website["locales"]), languages),
        ("store", {"en"} | {k for k, v in store.items() if isinstance(v, dict)}, languages),
        ("Android", {e.attrib["{http://schemas.android.com/apk/res/android}name"]
                     for e in android.findall("locale")}, languages),
        ("macOS", set(mac["CFBundleLocalizations"]), apple_languages),
        ("iOS Face ID", set(prompts), apple_languages),
    ):
        if actual != expected:
            errors.append(f"{name}: missing {sorted(expected - actual)}, unexpected {sorted(actual - expected)}")

    for lang in sorted(languages):
        listing = store if lang == "en" else store.get(lang, {})
        for field in STORE_FIELDS:
            if not listing.get(field):
                errors.append(f"{lang}: missing store field {field}")
        # App Store Connect measures this field in UTF-8 bytes.
        size = len(",".join(listing.get("keywords", [])).encode())
        if size > 100:
            errors.append(f"{lang}: store keywords use {size} bytes (maximum 100)")

    if errors:
        sys.exit("\n".join(errors))
    print(f"Verified native and store metadata for {len(languages)} locales.")


if __name__ == "__main__":
    main()
