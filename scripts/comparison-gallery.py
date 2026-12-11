#!/usr/bin/env python3
# Copyright © The Daybrite Project
# SPDX-License-Identifier: GPL-2.0-or-later
"""Build the offline reviewer gallery from the official press kit and two native walkthroughs."""
import argparse
import html
from pathlib import Path
import shutil
import struct
import zipfile

PRESS = "https://static.culturedcode.com/things/presskit/things-presskit-20251120.zip"
SCREENS = [("lists", "Lists", 1), ("today", "Today", 2), ("upcoming", "Upcoming", 3), ("capture", "Quick entry", 4), ("project", "Project", 5)]
OBSERVATIONS = {
    "lists": "Things places Quick Find in a search field above the lists. Day-Plan presents it as the first navigation row.",
    "today": "Both apps separate This Evening from the rest of Today. The checkbox shape, list spacing, and calendar typography differ.",
    "upcoming": "Both apps group events and tasks by date. Day-Plan puts the event time below its title. Things puts the time beside the event.",
    "capture": "Day-Plan accepts one checklist entry per line in the capture sheet. Things displays each entry with its own checkbox and exposes tags on the same sheet.",
    "project": "Both apps display project notes and named task sections. The Day-Plan fixture uses its own project and task names.",
}
PLATFORMS = [("ios-uikit", "Day-Plan · UIKit"), ("android-material", "Day-Plan · Material")]


def picture(path, label):
    with path.open("rb") as file:
        data = file.read(24)
    if len(data) != 24 or data[:8] != b"\x89PNG\r\n\x1a\n" or data[12:16] != b"IHDR":
        raise ValueError(f"Invalid PNG: {path}")
    w, h = struct.unpack(">II", data[16:])
    if w >= h or w < 240:
        raise ValueError(f"Expected a portrait phone capture: {path} ({w}×{h})")
    return (f'<figure><figcaption>{html.escape(label)}</figcaption>'
            f'<a href="{path.name}"><img src="{path.name}" width="{w}" height="{h}" '
            f'alt="{html.escape(label)}"></a><small>{w} × {h}</small></figure>')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("press_zip", type=Path, help=f"Download {PRESS}")
    parser.add_argument("--ios", required=True, type=Path, help="UIKit walkthrough screenshot directory")
    parser.add_argument("--android", required=True, type=Path, help="Material walkthrough screenshot directory")
    parser.add_argument("--out", type=Path, default=Path("build/things-comparison"))
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    sections = []
    with zipfile.ZipFile(args.press_zip) as kit:
        for key, title, number in SCREENS:
            ref = args.out / f"things-iphone-{key}.png"
            ref.write_bytes(kit.read(f"4 - Screenshots/things-iphone-{number}.png"))
            images = [picture(ref, "Things · iPhone")]
            for (platform, label), source in zip(PLATFORMS, (args.ios, args.android), strict=True):
                dest = args.out / f"{platform}-{key}.png"
                shutil.copyfile(source / f"comparison-{key}.png", dest)
                images.append(picture(dest, label))
            sections.append(f'<section id="{key}"><h2>{title}</h2><p>{OBSERVATIONS[key]}</p><div class="screens">{"".join(images)}</div></section>')
    nav = " ".join(f'<a href="#{key}">{title}</a>' for key, title, _ in SCREENS)
    page = f"""<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>Day-Plan · Mobile comparison</title>
<style>
*{{box-sizing:border-box}}html{{color-scheme:light dark}}body{{font:16px/1.5 system-ui,sans-serif;margin:auto;padding:32px;max-width:1280px}}
h1,h2{{letter-spacing:-.035em}}h1{{font-size:2.2rem}}nav a{{margin-right:1.1em}}section{{margin-top:2.4rem;border-top:1px solid #8886}}
.screens{{display:grid;grid-template-columns:repeat(3,minmax(165px,1fr));gap:16px;overflow-x:auto}}
figure{{margin:0;min-width:0}}figcaption{{font-weight:650;margin-bottom:8px}}img{{width:100%;height:clamp(330px,60vw,660px);object-fit:contain;object-position:center top;background:white}}small,footer{{opacity:.8}}footer{{margin:2em 0}}a{{color:inherit}}
</style>
<header><h1>Day-Plan · Mobile comparison</h1><p>Things for iPhone alongside native Day-Plan captures on iOS and Android. Each Day-Plan run starts with an in-memory library and follows the same planning walkthrough. Tap an image to inspect its original pixels.</p><nav>{nav}</nav></header>
<main>{''.join(sections)}</main>
<footer>Things reference images © Cultured Code, from the <a href="{PRESS}">official press kit</a>. The device frames are part of the supplied artwork. Things is available on <a href="https://culturedcode.com/things/support/articles/2803552/">Apple platforms</a>. Day-Plan captures and synthetic fixture content © The Daybrite Project, CC-BY-SA-4.0.</footer></html>"""
    (args.out / "index.html").write_text(page, encoding="utf-8")


if __name__ == "__main__":
    main()
