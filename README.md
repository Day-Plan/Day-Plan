# Day-Plan

Day-Plan is an offline notes and task app built with Day. Its sidebar, item list, and editor share a window on desktop and become a navigation stack on phones. The same Rust application serves macOS, iPhone and iPad, Android, GTK and Qt on Linux, Windows, HarmonyOS, and the browser.

Capture a task, notes, and a multiline checklist together. Organize work into areas, projects, and project headings. Use Today and This Evening for the day’s work, Upcoming for future starts and deadlines, Anytime for available work, Someday for deferred items, and Logbook for completed or canceled work. A start date and a deadline can coexist. Tasks and projects can repeat daily, weekly, monthly, or yearly, on a fixed schedule or after completion. Fixed schedules create each due occurrence even if an earlier one remains open.

The search bar at the top of each task list searches the whole planner by title, note, checklist text, tag, or project name. Clear the search to return to the list you were viewing. A tag on an area or project applies to its tasks when filtering. The editor supports Markdown note preview and local-time reminders. Import an iCalendar file or paste its contents under Calendars to include its agenda in Today and Upcoming. Import a replacement file when the source calendar changes. Calendar data and reminder settings synchronize with the planner. System notification delivery depends on the host and its permissions. Due reminders are also shown inside the open app.

Use the Inbox, Today, and Quick Find launcher shortcuts on supported hosts. A capture link such as `dayplan://add?title=Read&notes=Chapter%202&checklist-items=Summarize` opens a draft for review. Android also accepts text and web links from the system share menu.

## Build

The repository is [Day-Plan/Day-Plan](https://github.com/Day-Plan/Day-Plan). The app uses the Day CLI and Rust 1.100 or later. The Cargo manifest requests Day crates from crates.io using `0.*`. Tagged releases and App Fair rebuilds use the versions in the checked-in `Cargo.lock` and the published Day CLI matching the locked framework version.

```sh
cargo metadata --locked --format-version 1 > /dev/null
cargo test --locked
day launch -t macos-appkit
day launch -t web-dom
```

`cargo test` runs the merge laws, SQLite reopen and rollback cases, three-device synchronization through one folder, and request-level fault tests. The WebDAV integration tests bind ephemeral loopback ports and use synthetic data. Run the portable UI walkthrough on a device with `day launch -t ios-uikit --env DAY_PLAN_WALKTHROUGH=1 --script dayscript/demo.yaml --script dayscript/status.yaml`. The walkthrough uses an in-memory library when that variable is set. Its captures supply the storefront gallery. For software-emulated HarmonyOS, use the companion Day CLI and runtime with per-screenshot timeout support.

## Synchronization

Under **WebDAV sync**, select or enter the HTTPS server, enter the folder, username and app password, then choose **Connect and sync**. Use the same folder on every device. Day-Plan verifies conditional writes before connecting and stores planner documents under `day-plan-v2/` in that folder. Use private collections and accounts you trust with the contents. Stored notes and sync files are readable to the server operator. Native builds keep credentials in the platform keychain. Browsers retain the password for the current session and require a server that permits cross-origin WebDAV and exposes ETag. The web app stores SQLite in the browser’s origin-private file system. On static HTTPS hosts such as GitHub Pages, its service worker enables cross-origin isolation on the first visit and reloads the same URL.

**Allow limited networks** defaults to on for each device. **Sync now** and pull-to-refresh
can use cellular, personal hotspots and Low Data Mode. Turn the switch off to restrict
manual sync too. Automatic sync at launch, after edits and on a timer waits for an
unrestricted connection.

The local SQLite database stores each document and its causal history together. Task status, title, notes, start, deadline, reminder, project, heading, per-list order, and each tag have separate causal registers. Quick entry commits its checklist and task together. Completing a repeating task derives the next task and checklist IDs deterministically so concurrent offline completions can merge. Concurrent title and note edits are available in the editor until a version is chosen. Completion and trash take precedence over concurrent reopen and restore. A later edit made after observing both versions supersedes them. A missing server file is repaired from local state.

The [day-sync collection engine](https://github.com/daybrite/day-sync/blob/main/docs/document-collections.md)
groups planner documents into at most 16 compressed files by the first hex digit of
their IDs. Each file has an 8 MiB limit both before and after compression. A change
report or a single directory listing identifies the files to fetch. A small edit
transfers the whole affected file. A new device can load the library in 17 requests
on a server with strong listing ETags, excluding enrollment. The client verifies
writes and merges with the latest local state before saving a receipt. A simultaneous
local edit stays queued.

Automatic sync coalesces typing for two seconds, with a ten-second deadline. Idle
checks gradually slow from 15 seconds to four minutes. Foreground entry requests a
refresh. Pull down on a planner list or use **Sync now** for a manual check.
**Change sync folder** merges local documents into the selected folder after successful
verification. Disconnecting keeps both the local planner and remote files.

This development version starts with `day-plan-v2.sqlite` and a new server directory.
It leaves earlier databases and server files untouched and does not migrate them.
Use the same version on all devices.

For the device round-trip test, set `DAY_PLAN_TEST_DAV_URL`, `DAY_PLAN_TEST_DAV_USER`, and `DAY_PLAN_TEST_DAV_PASSWORD` for a dedicated writable HTTPS test collection. Run `python3 scripts/test-device-sync.py --ios <simulator-uuid> --android <emulator-serial>`. It creates one uniquely named synthetic task, edits and completes it on Android, and reads it on a fresh iOS replica. The fixture remains in the test collection’s Logbook.

## Project structure

- `src/model.rs` defines document validation, merge rules, and smart views.
- `src/database.rs` opens the shared collection and owns planner-specific SQLite transactions.
- `src/sync.rs` exchanges planner documents through day-sync and day-webdav.
- `src/scene.rs`, `navigation.rs`, `editor.rs`, `organize.rs`, and `accounts.rs` connect the model to native controls.
- `resource/locales/` holds the interface strings and sample planner entries in all 13 supported languages. The store walkthrough uses the sample entries in each locale’s `showcase.ftl`.

## App Fair distribution

The base and App Fair flavors both use `org.appfair.app.SkipNotes`. The Apple listing is 6740916318. Version 1.0.0 starts at build 60, following Skip Notes build 59. The new app opens its own database. Export any needed Skip Notes data before installing the replacement.

`day --flavor appfair store stage` produces Fastlane metadata for the Apple App Store, Google Play, and Mac App Store from `store/storefront.toml`. All three listings support English, Arabic, German, Spanish, French, Hindi, Indonesian, Italian, Japanese, Korean, Brazilian Portuguese, Russian, and Simplified Chinese. Release CI runs the localized walkthrough on each store device. To check and stage the gallery locally after capture, run the following commands.

```sh
day localize check
day screenshot index --out build/day/screenshots/gallery.json
day --flavor appfair store screenshots build/day/screenshots/gallery.json
day --flavor appfair store stage --screenshots build/day/screenshots/gallery.json
```

The macOS distribution build is sandboxed with outgoing network access. The workflow builds the declared targets and runs the screenshot walkthrough. Signing, App Fair submission, and store upload are release actions.

Google Play’s listing icon and feature graphic are uploaded separately in Play Console. [Artwork and upload instructions](store/google-play/README.md)

## License

Day-Plan’s application code is licensed under the GNU General Public License, version 2 or (at your option) any later version. [GPL version 2 license text](LICENSE.txt)

The Day framework and its native runner templates use the Mozilla Public License 2.0. Other dependencies retain their own licenses and notices. [Day dependency license](LICENSES/MPL-2.0.txt)

For each release, review direct and transitive dependencies for public source, DFSG-compliant licenses, and terms that permit distribution with Day-Plan through its stores. For each prebuilt dependency, record its source revision, build instructions, build environment, and evidence that rebuilding reproduces the shipped binary. [App Fair inclusion criteria](https://appfair.org/docs/inclusion-criteria/#license-and-dependencies)

Original artwork and other app-owned resources, including translations, icons, audio, and data, are licensed under [Creative Commons Attribution-ShareAlike 4.0 International](https://creativecommons.org/licenses/by-sa/4.0/) (`CC-BY-SA-4.0`). Third-party resources retain their own licenses and attribution.

## Release dependency policy

Keep external pre-1.0 Day crates at `"0.*"` and check in `Cargo.lock`.
Dependabot proposes compatible updates daily. CI builds the checked-in crates.io lock on
pushes, pull requests and releases. Before a release, stage the version or build-number
change, run `git day-lock refresh`, review and stage `Cargo.lock`, then run `git day-lock check`.
Committing or pushing requires the maintainer’s explicit permission.

[Shared release policy and one-time hook setup](https://github.com/daybrite/actions/blob/v1/README.md#app-release-dependencies)
