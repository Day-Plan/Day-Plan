// Copyright © The Daybrite Project
// SPDX-License-Identifier: GPL-2.0-or-later
use day::prelude::*;
use day_persistence::Sqlite;
use day_piece_settings::prelude::*;
mod accounts;
mod calendar;
mod database;
mod editor;
mod model;
mod navigation;
mod organize;
mod reminders;
mod scene;
mod sync;

day::resources!();
day::day_start!(options: res::window_options(), root);

fn walkthrough() -> bool {
    day::env("DAY_PLAN_WALKTHROUGH").as_deref() == Some("1")
}

fn open() -> Result<scene::Scene, day_persistence::DbError> {
    if walkthrough() {
        return scene::Scene::open(database::Database::open(Sqlite::memory())?);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let driver = Sqlite::app_data("day-plan-v1.sqlite")?;
    #[cfg(target_arch = "wasm32")]
    let driver = Sqlite::at("day-plan-v1.sqlite");
    scene::Scene::open(database::Database::open(driver)?)
}
#[cfg(not(target_arch = "wasm32"))]
fn retry_storage(attempt: Signal<u32>) {
    attempt.update(|v| *v += 1);
}

#[cfg(target_arch = "wasm32")]
fn retry_storage(_: Signal<u32>) {
    #[link(wasm_import_module = "env")]
    unsafe extern "C" {
        fn day_plan_retry_storage();
    }
    // SAFETY: the app’s storage module supplies this no-argument browser import.
    unsafe { day_plan_retry_storage() };
}
fn receive(sc: scene::Scene, draft: scene::Draft) {
    sc.selected.set(None);
    navigate("inbox");
    sc.scope.set(Some("inbox".into()));
    sc.incoming.set(Some(draft));
}

fn from_link(raw: &str) -> Option<scene::Draft> {
    let link = url::Url::parse(raw).ok()?;
    match link.scheme() {
        "https" | "http" => Some(scene::Draft {
            title: raw.to_owned(),
            ..Default::default()
        }),
        "dayplan" if link.host_str() == Some("add") && matches!(link.path(), "" | "/") => {
            let mut draft = scene::Draft::default();
            for (key, value) in link.query_pairs() {
                match key.as_ref() {
                    "title" => draft.title = value.into_owned(),
                    "notes" => draft.notes = value.into_owned(),
                    "checklist-items" => draft.checklist = value.into_owned(),
                    _ => {}
                }
            }
            Some(draft)
        }
        _ => None,
    }
}

pub fn root() -> impl Piece {
    let prefs = Preferences::new()
        .about(About::from_manifest().website("https://github.com/Day-Plan/Day-Plan"))
        .group(general_group(res::locales::ALL))
        // The App Fair group: about the project, the donation link, the other App Fair apps.
        .provider(&day_piece_appfair::APP_FAIR)
        .install();
    let attempt = Signal::new(0u32);
    switch(
        move || attempt.get(),
        move |_| {
            let Ok(sc) = open() else {
                let message = res::str::storage_failed();
                #[cfg(target_arch = "wasm32")]
                let message = if Sqlite::web_storage().is_err() {
                    res::str::browser_storage_unavailable()
                } else {
                    message
                };
                return column((
                    label(message),
                    button(res::str::retry())
                        .id(day::id!(retry_storage))
                        .action(move || retry_storage(attempt)),
                ))
                .padding(Space::XL)
                .any();
            };
            sc.advance_regular();
            reminders::install(sc);
            day::on_open_url(move |url| {
                if let Some(draft) = from_link(url) {
                    receive(sc, draft);
                    return true;
                }
                false
            });
            day::on_shared_text(move |text| {
                let (title, notes) = text.trim().split_once('\n').unwrap_or((text.trim(), ""));
                receive(
                    sc,
                    scene::Draft {
                        title: title.trim().into(),
                        notes: notes.trim().into(),
                        ..Default::default()
                    },
                );
            });
            app_menu(vec![
                sub_menu(
                    res::str::menu_file(),
                    vec![
                        menu_item(res::str::new_task())
                            .shortcut(Shortcut::primary("n"))
                            .action(move || sc.new_item(model::Kind::Task, String::new())),
                        menu_item(res::str::new_note())
                            .shortcut(Shortcut::primary("n").shift())
                            .action(move || sc.new_item(model::Kind::Note, String::new())),
                        menu_role(MenuRole::CloseWindow),
                    ],
                ),
                sub_menu(
                    res::str::menu_edit(),
                    vec![
                        menu_item(res::str::find())
                            .shortcut(Shortcut::primary("f"))
                            .action(move || {
                                sc.query.set(String::new());
                                sc.selected.set(None);
                                sc.scope.set(Some("find".into()));
                                day::focus_search();
                            }),
                        menu_role(MenuRole::Cut),
                        menu_role(MenuRole::Copy),
                        menu_role(MenuRole::Paste),
                        menu_role(MenuRole::SelectAll),
                    ],
                ),
            ]);
            day::task(async move {
                accounts::sync(sc);
                let mut ticks = 0;
                loop {
                    day::sleep(5000).await;
                    ticks += 1;
                    sc.advance_regular();
                    sc.today.set_if_changed(scene::today());
                    if sc.dirty.get_untracked() || ticks == 12 {
                        accounts::sync(sc);
                    }
                    if ticks == 12 {
                        ticks = 0;
                    }
                }
            });
            navigation::shell(sc, prefs.clone()).any()
        },
    )
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
