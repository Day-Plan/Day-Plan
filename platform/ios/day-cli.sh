#!/bin/sh
# SPDX-License-Identifier: GPL-2.0-or-later
set -eu

# Xcode launched from Finder uses a shorter PATH than a login shell.
export PATH="$PATH:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin"
case "$*" in
    "xcode-backend stage-strings") ;;
    *) exec "${DAY_BIN:-day}" "$@" ;;
esac

"${DAY_BIN:-day}" "$@"

# Day 0.7.21 writes the shortcut titles over Xcode's compiled InfoPlist.strings.
# Restore the localized Face ID prompt in the same table before Xcode signs it.
catalog="${0%/*}/Runner/InfoPlist.xcstrings"
resources="$TARGET_BUILD_DIR/$UNLOCALIZED_RESOURCES_FOLDER_PATH"
for strings in "$resources"/*.lproj/InfoPlist.strings; do
    directory=${strings%/*}
    language=${directory##*/}
    language=${language%.lproj}
    prompt=$(/usr/bin/plutil -extract "strings.NSFaceIDUsageDescription.localizations.$language.stringUnit.value" raw -o - "$catalog")
    /usr/bin/plutil -convert binary1 "$strings"
    /usr/bin/plutil -replace NSFaceIDUsageDescription -string "$prompt" "$strings"
done
