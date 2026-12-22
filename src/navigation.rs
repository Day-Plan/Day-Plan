// Copyright © The Daybrite Project
// SPDX-License-Identifier: GPL-2.0-or-later
use crate::{
    editor,
    model::{Document, Kind, in_scope},
    organize, res,
    scene::{Scene, color, name},
};
use day::prelude::*;
use std::collections::BTreeSet;

day::routes! { enum Smart { Inbox => "inbox", Today => "today", Upcoming => "upcoming", Anytime => "anytime", Someday => "someday", Logbook => "logbook", Trash => "trash", Find => "find" } }

// Keep the add glyph white in both appearances. Adjust only the fill's lightness
// so the native button's contrast calculation picks white, including after 8-bit rounding.
pub(crate) fn add_button_fill(accent: Color) -> Color {
    let (mut lightness, chroma, hue) = accent.to_oklch();
    let mut fill = accent;
    while fill.contrast(Color::WHITE) < 5.0 {
        lightness -= 0.01;
        fill = Color::oklch(lightness, chroma, hue);
    }
    fill
}

fn add_button_tint() -> Ink {
    if let Some(tint) = day::app_tint() {
        Ink::adaptive(add_button_fill(tint.light), add_button_fill(tint.dark))
    } else {
        add_button_fill(Ink::from(day::SystemColor::Accent).resolved()).into()
    }
}

fn smart(key: &str) -> (LocalizedText, VectorName, Color) {
    match key {
        "today" => (
            res::str::today(),
            res::vectors::today_star,
            Color::hex(0xF5BE00),
        ),
        "upcoming" => (
            res::str::planned(),
            res::vectors::calendar,
            Color::hex(0xE94666),
        ),
        "anytime" => (
            res::str::anytime(),
            res::vectors::layers,
            Color::hex(0x4AA6A1),
        ),
        "someday" => (
            res::str::someday(),
            res::vectors::archive,
            Color::hex(0xB7A365),
        ),
        "logbook" => (
            res::str::completed(),
            res::vectors::logbook,
            Color::hex(0x65AC74),
        ),
        "trash" => (res::str::trash(), res::vectors::trash_bin, color("slate")),
        "find" => (res::str::quick_find(), res::vectors::search, color("slate")),
        "inbox" => (res::str::inbox(), res::vectors::inbox, Color::hex(0x319FEB)),
        _ => (res::str::list(), res::vectors::project, color("blue")),
    }
}
fn scope_title(sc: Scene) -> String {
    let key = sc.list_scope();
    if let Some(tag) = key.strip_prefix("tag:") {
        return tag.into();
    }
    sc.library
        .with(|l| l.get(&key).map(name))
        .unwrap_or_else(|| smart(&key).0.format())
}
fn summary(d: &Document, sc: Scene) -> String {
    let date = d.get("due");
    if !date.is_empty() {
        return if date < sc.today.get().as_str() && !d.flag("done") {
            res::str::overdue(date.to_owned())
        } else {
            res::str::due_on(date.to_owned())
        }
        .format();
    }
    if !d.tags().is_empty() {
        return d.tags().join(", ");
    }
    sc.library.with(|l| {
        l.get(d.get("parent"))
            .filter(|p| !p.flag("trash"))
            .map(name)
            .unwrap_or_default()
    })
}
fn change_done(sc: Scene, d: Document) {
    sc.edit(&d.id, "done", if d.flag("done") { "0" } else { "1" }.into());
}
#[derive(Clone, PartialEq)]
struct PlannerRow {
    id: String,
    title: String,
    detail: String,
    section: String,
    kind: Kind,
    done: bool,
    cancelled: bool,
    color: String,
}

fn planner_search(sc: Scene) -> impl Piece {
    let field = search_field(sc.query)
        .placeholder(res::str::quick_find())
        .a11y(|a| {
            a.label(res::str::quick_find())
                .hint(res::str::search_library())
        })
        .id(day::id!(quick_find));
    // The native search widget owns its magnifier and clear action.
    field.padding(Space::M)
}

fn middle(sc: Scene) -> impl Piece {
    let visible = day::reactive::Memo::new(move || sc.visible());
    let draft = Signal::new(String::new());
    let composing = Signal::new(false);
    let notes = Signal::new(String::new());
    let steps = Signal::new(String::new());
    watch(
        move || (sc.scope.get(), sc.incoming.get()),
        move |(scope, incoming), _| {
            if scope.as_deref() == Some("inbox")
                && let Some(incoming) = incoming
            {
                draft.set(incoming.title.clone());
                notes.set(incoming.notes.clone());
                steps.set(incoming.checklist.clone());
                sc.incoming.set(None);
                composing.set(true);
            }
        },
    );
    let save = move |kind| {
        let title = draft.get_untracked();
        if title.trim().is_empty() && kind == Kind::Task {
            return;
        }
        let saved = sc.capture_item(
            kind,
            title.trim().into(),
            &notes.get_untracked(),
            &steps.get_untracked(),
        );
        if saved.is_some() {
            composing.set(false);
        }
    };
    let capture = move || save(Kind::Task);
    let events = crate::calendar::visible_events(sc);
    let displayed = day::reactive::Memo::new(move || {
        let scope = sc.list_scope();
        let today = sc.today.get();
        let mut rows = visible.with(|docs| {
            sc.library.with(|library| {
                docs.iter()
                    .map(|d| PlannerRow {
                        id: d.id.clone(),
                        title: name(d),
                        detail: summary(d, sc),
                        section: sc.section(d, &scope, &today, library),
                        kind: d.kind,
                        done: d.flag("done"),
                        cancelled: d.get("done") == "cancelled",
                        color: d.get("color").to_owned(),
                    })
                    .collect::<Vec<_>>()
            })
        });
        if scope == "upcoming" {
            let tomorrow = crate::scene::tomorrow(&today);
            events.with(|data| {
                for (i, event) in data.iter().enumerate() {
                    let date =
                        day::datetime::DayDate::from_epoch_days(event.start.div_euclid(86400))
                            .to_string();
                    rows.push(PlannerRow {
                        id: format!("event:{i}"),
                        title: event.name(),
                        detail: event.time(),
                        section: date.max(tomorrow.clone()),
                        kind: Kind::Calendar,
                        done: false,
                        cancelled: false,
                        color: String::new(),
                    });
                }
            });
            // Preserve manual task order and chronological event order inside each day.
            rows.sort_by(|a, b| {
                a.section
                    .cmp(&b.section)
                    .then_with(|| (a.kind != Kind::Calendar).cmp(&(b.kind != Kind::Calendar)))
            });
        }
        rows
    });
    let rows = switch(
        move || {
            (
                displayed.with(|rows| rows.iter().any(|r| !r.section.is_empty())),
                sc.account.with(Option::is_some),
            )
        },
        move |&(grouped, connected)| {
            let list = item_rows(sc, visible, displayed, grouped);
            if !connected {
                return list.any();
            }
            // A native pull raises this signal before the callback. Keep it separate
            // from the sync lock and end the gesture when the running transfer settles.
            let refreshing = Signal::new(false);
            watch(
                move || sc.busy.get(),
                move |busy, _| {
                    if !busy {
                        refreshing.set(false);
                    }
                },
            );
            pull_to_refresh(refreshing, list)
                .on_refresh(move || crate::accounts::sync(sc))
                .id(day::id!(planner_refresh))
                .any()
        },
    )
    .grow(Dimension::Both);
    column((
        row((
            vector(move || smart(&sc.list_scope()).1)
                .template()
                .tint(move || smart(&sc.list_scope()).2)
                .frame(27.0, 27.0)
                .decorative(),
            label(move || scope_title(sc))
                .font(Font::Title)
                .weight(FontWeight::Bold)
                .a11y(|a| a.role(Role::Heading(1))),
            spacer(),
            when(
                move || crate::model::valid_id(&sc.list_scope()),
                move || {
                    button(res::str::details())
                        .image(ImageName::from(res::vectors::ellipsis))
                        .icon_only()
                        .plain()
                        .id(day::id!(collection_details))
                        .action(move || sc.selected.set(sc.scope.get_untracked()))
                },
            ),
        ))
        .spacing(Space::S)
        .padding(Space::L),
        cover(composing, move |_| {
            column((
                text_field(draft)
                    .placeholder(res::str::quick_capture())
                    .a11y(|a| a.label(res::str::title()))
                    .id(day::id!(quick_capture))
                    .on_submit(capture),
                text_area(notes)
                    .placeholder(res::str::body())
                    .a11y(|a| a.label(res::str::body()))
                    .min_lines(2)
                    .id(day::id!(capture_notes)),
                text_area(steps)
                    .placeholder(res::str::capture_steps())
                    .a11y(|a| a.label(res::str::steps()))
                    .min_lines(2)
                    .id(day::id!(capture_steps)),
                row((
                    button(res::str::cancel())
                        .plain()
                        .action(move || composing.set(false)),
                    button(res::str::new_note())
                        .image(ImageName::from(res::vectors::square_and_pencil))
                        .icon_only()
                        .plain()
                        .id(day::id!(new_note))
                        .action(move || save(Kind::Note)),
                    spacer(),
                    button(res::str::save())
                        .prominent()
                        .id(day::id!(capture))
                        .action(capture),
                ))
                .spacing(Space::S),
            ))
            .spacing(Space::M)
            .padding(Space::L)
        })
        .half_sheet(),
        planner_search(sc),
        when(
            move || {
                sc.library.with(|l| {
                    l.get(&sc.list_scope())
                        .is_some_and(|p| p.kind == Kind::List && !p.get("body").is_empty())
                })
            },
            move || {
                label(move || {
                    sc.library.with(|l| {
                        sc.scope
                            .get()
                            .and_then(|id| l.get(&id))
                            .map(|p| p.get("body").to_owned())
                            .unwrap_or_default()
                    })
                })
                .secondary()
                .padding(Space::S)
            },
        ),
        when(
            move || {
                sc.list_scope() != "find"
                    && sc
                        .library
                        .with(|l| l.values().any(|d| !d.flag("trash") && !d.tags().is_empty()))
            },
            move || {
                let options = move || {
                    sc.library.with(|l| {
                        let tags = l
                            .values()
                            .filter(|d| !d.flag("trash"))
                            .flat_map(Document::tags)
                            .collect::<BTreeSet<_>>();
                        std::iter::once((String::new(), res::str::all_tags().format()))
                            .chain(tags.into_iter().map(|tag| (format!("tag:{tag}"), tag)))
                            .collect::<Vec<_>>()
                    })
                };
                labeled(
                    res::str::filter_tag(),
                    picker(sc.tag_filter, options).id(day::id!(tag_filter)),
                )
                .padding(Space::S)
            },
        ),
        crate::calendar::agenda(sc, events),
        rows,
        when(
            move || sc.can_capture() && !composing.get(),
            move || {
                row((
                    spacer(),
                    button(res::str::new_task())
                        .image(ImageName::from(res::vectors::plus))
                        .icon_only()
                        .prominent()
                        .tint(add_button_tint())
                        .id(day::id!(quick_add))
                        .action(move || {
                            draft.set(String::new());
                            notes.set(String::new());
                            steps.set(String::new());
                            composing.set(true);
                        })
                        .frame(50.0, 50.0)
                        .corner_radius(25.0),
                ))
                .padding(Space::M)
            },
        ),
    ))
    .grow(Dimension::Both)
    .background(Ink::adaptive(Color::hex(0xFFFFFF), Color::hex(0x191A1D)))
    .toolbar(vec![
        toolbar_menu(
            day::id!(list_actions),
            res::str::list_actions(),
            vec![
                menu_item(res::str::new_task())
                    .action(move || sc.new_item(Kind::Task, String::new())),
                menu_item(res::str::new_note())
                    .action(move || sc.new_item(Kind::Note, String::new())),
                menu_item(res::str::sync_now())
                    .enabled(move || sc.account.with(Option::is_some) && !sc.busy.get())
                    .action(move || crate::accounts::sync(sc)),
            ],
        )
        .image(res::vectors::ellipsis),
    ])
}
fn item_rows(
    sc: Scene,
    visible: day::reactive::Memo<Vec<Document>>,
    displayed: day::reactive::Memo<Vec<PlannerRow>>,
    grouped: bool,
) -> impl Piece {
    let rows = list(
        items(move || displayed.get(), |d: &PlannerRow| d.id.clone()),
        move |slot| {
            row((
                switch(
                    move || slot.field(|d| d.kind == Kind::Task),
                    move |is_task| {
                        if *is_task {
                            button(move || {
                                if slot.field(|d| d.done) {
                                    res::str::reopen()
                                } else {
                                    res::str::done()
                                }
                                .format()
                            })
                            .image(move || {
                                let glyph = if slot.field(|d| d.cancelled) {
                                    res::vectors::xmark
                                } else if slot.field(|d| d.done) {
                                    res::vectors::checkmark
                                } else {
                                    res::vectors::rectangle
                                };
                                ImageName::from(glyph)
                            })
                            .icon_only()
                            .plain()
                            // The glyph alone tells done from cancelled; say it in words.
                            .a11y(move |a| {
                                a.value(move || {
                                    if slot.field(|d| d.cancelled) {
                                        res::str::task_cancelled().format()
                                    } else if slot.field(|d| d.done) {
                                        res::str::task_completed().format()
                                    } else {
                                        String::new()
                                    }
                                })
                            })
                            .id_of(move || day::id!(row_done, slot.key()))
                            .action(move || {
                                let row = slot.get();
                                sc.edit(&row.id, "done", if row.done { "0" } else { "1" }.into());
                            })
                            .any()
                        } else {
                            vector(move || {
                                slot.field(|d| match d.kind {
                                    Kind::Calendar => res::vectors::calendar,
                                    Kind::List => res::vectors::project,
                                    Kind::Group => res::vectors::stack,
                                    _ => res::vectors::kind_note,
                                })
                            })
                            .template()
                            .tint(move || slot.field(|d| color(&d.color)))
                            // The glyph is the only sign of the row's kind.
                            .a11y(move |a| {
                                a.label(move || {
                                    slot.field(|d| match d.kind {
                                        Kind::Calendar => res::str::calendar_event(),
                                        Kind::List => res::str::list(),
                                        Kind::Group => res::str::group(),
                                        _ => res::str::note(),
                                    })
                                    .format()
                                })
                            })
                            .frame(24.0, 24.0)
                            .any()
                        }
                    },
                ),
                column((
                    label(move || slot.field(|d| d.title.clone()))
                        .font(Font::Body)
                        .single_line(),
                    when(
                        move || !slot.field(|d| d.detail.is_empty()),
                        move || {
                            label(move || slot.field(|d| d.detail.clone()))
                                .font(Font::Footnote)
                                .secondary()
                                .single_line()
                        },
                    ),
                ))
                .align(HAlign::Leading)
                .spacing(Space::XS)
                .grow(Dimension::Width),
            ))
            .spacing(Space::S)
            .padding(Space::S)
            .context_menu(move || {
                let Some(d) = sc.library.with_untracked(|l| l.get(&slot.key()).cloned()) else {
                    return Vec::new();
                };
                let mut menu = vec![];
                if d.kind == Kind::Task && !d.flag("trash") {
                    let task = d.clone();
                    menu.push(
                        menu_item(if d.flag("done") {
                            res::str::reopen()
                        } else {
                            res::str::done()
                        })
                        .action(move || change_done(sc, task.clone())),
                    );
                }
                if d.kind == Kind::Task && !d.flag("done") && !d.flag("trash") {
                    let id = d.id.clone();
                    menu.push(
                        menu_item(res::str::cancel_task())
                            .action(move || sc.edit(&id, "done", "cancelled".into())),
                    );
                }
                if sc.can_reorder()
                    && let Some(index) =
                        visible.with(|docs| docs.iter().position(|row| row.id == d.id))
                {
                    if index > 0 {
                        menu.push(
                            menu_item(res::str::move_up())
                                .action(move || sc.reorder(index, index - 1)),
                        );
                    }
                    if index + 1 < visible.with(Vec::len) {
                        menu.push(
                            menu_item(res::str::move_down())
                                .action(move || sc.reorder(index, index + 1)),
                        );
                    }
                }
                let trash = d.flag("trash");
                menu.push(
                    menu_item(if trash {
                        res::str::restore()
                    } else {
                        res::str::move_trash()
                    })
                    .action(move || sc.edit(&d.id, "trash", if trash { "0" } else { "1" }.into())),
                );
                menu
            })
        },
    );
    let rows = if grouped {
        rows.sections(
            move |i| {
                displayed.with(|rows| rows.get(i).map(|r| r.section.clone()).unwrap_or_default())
            },
            move |slot| {
                let title = move || slot.field(|d| d.section.clone());
                when(
                    move || !title().is_empty(),
                    move || {
                        label(move || {
                            let key = title();
                            match day::datetime::DayDate::parse_iso(&key) {
                                Some(date) => {
                                    let formatted = day::format_date(
                                        (date.to_epoch_days() * 86400) as f64,
                                        day::DateFields::MonthDay,
                                    );
                                    if key == crate::scene::tomorrow(&sc.today.get()) {
                                        res::str::tomorrow_date(formatted).format()
                                    } else {
                                        formatted
                                    }
                                }
                                None => key,
                            }
                        })
                        .font(Font::Headline)
                        .a11y(|a| a.role(Role::Heading(2)))
                        .padding(Space::S)
                    },
                )
                .height(move || if title().is_empty() { 0.0 } else { 36.0 })
            },
        )
    } else {
        rows
    };
    rows.row_height(RowHeight::Uniform(50.0))
        .reorderable(
            Reorder::new(move |from, to| {
                let indices =
                    displayed.with(|r| Some((r.get(from)?.id.clone(), r.get(to)?.id.clone())));
                if let Some((a, b)) = indices.and_then(|(a, b)| {
                    visible.with(|v| {
                        Some((
                            v.iter().position(|d| d.id == a)?,
                            v.iter().position(|d| d.id == b)?,
                        ))
                    })
                }) {
                    sc.reorder(a, b);
                }
            })
            .enabled(move || sc.can_reorder()),
        )
        .on_select(move |id: String| {
            if id.starts_with("event:") {
                if let Some(event) =
                    displayed.with(|rows| rows.iter().find(|r| r.id == id).cloned())
                {
                    day::task(async move {
                        Alert::new(event.title)
                            .message(event.detail)
                            .button(res::str::close(), ())
                            .present()
                            .await;
                    });
                }
                return;
            }
            if sc.library.with_untracked(|l| {
                l.get(&id).is_some_and(|p| {
                    matches!(p.kind, Kind::List | Kind::Group)
                        && !p.flag("done")
                        && !p.flag("trash")
                })
            }) {
                sc.query.set(String::new());
                navigate(&id);
            } else {
                sc.selected.set(Some(id));
            }
        })
        .selected_rows(move || {
            sc.selected
                .get()
                .and_then(|id| displayed.with(|rows| rows.iter().position(|r| r.id == id)))
                .into_iter()
                .collect()
        })
        .swipe_leading(move |i| {
            let row = displayed.with(|rows| {
                rows.get(i)
                    .and_then(|r| sc.library.with(|lib| lib.get(&r.id).cloned()))
            });
            row.filter(|d| d.kind == Kind::Task && !d.flag("trash"))
                .map(|d| {
                    swipe_action(if d.flag("done") {
                        res::str::reopen()
                    } else {
                        res::str::done()
                    })
                    .symbol(crate::res::vectors::checkmark.symbol())
                    .action(move || change_done(sc, d.clone()))
                })
                .into_iter()
                .collect()
        })
        .empty(move || {
            column((
                vector(move || smart(&sc.list_scope()).1)
                    .template()
                    .tint(color("iris"))
                    .frame(38.0, 38.0)
                    .decorative(),
                label(move || match sc.list_scope().as_str() {
                    "find" => res::str::empty_search(),
                    "today" => res::str::empty_today(),
                    "inbox" => res::str::empty_inbox(),
                    _ => res::str::empty_list(),
                })
                .font(Font::Headline),
                when(
                    move || sc.can_capture(),
                    move || {
                        label(move || {
                            if sc.scope.get().as_deref() == Some("today") {
                                res::str::empty_day_hint()
                            } else {
                                res::str::empty_capture()
                            }
                            .format()
                        })
                        .secondary()
                        .align(TextAlign::Center)
                    },
                ),
            ))
            .spacing(Space::M)
            .padding(Space::L)
        })
        .id(day::id!(item_list))
        .grow(Dimension::Both)
}

fn is_planner_list(scope: Option<&str>) -> bool {
    !matches!(
        scope,
        None | Some("organize" | "servers" | "settings" | "calendars")
    )
}

pub fn focus_find(sc: Scene) {
    sc.selected.set(None);
    if !is_planner_list(sc.scope.get_untracked().as_deref()) {
        navigate("inbox");
    }
    // A compact host retains the list even while its native view is detached.
    // Focus the field once it is on screen, unless the user has moved elsewhere.
    let target = sc.scope.get_untracked();
    let deadline = day::frame::now_secs() + 2.0;
    day::frame::subscribe(move |_| {
        use std::ops::ControlFlow;
        if sc.scope.get_untracked() != target || day::frame::now_secs() >= deadline {
            return ControlFlow::Break(());
        }
        day_core::with_tree(|tree| {
            let Some(field) = tree.find_by_id(day::id!(quick_find).as_str()) else {
                return ControlFlow::Continue(());
            };
            if !tree.ui_idle()
                || tree
                    .read_native(field)
                    .is_some_and(|s| s.visible == Some(false))
            {
                return ControlFlow::Continue(());
            }
            tree.focus_node(field, true);
            ControlFlow::Break(())
        })
    })
    .in_scope();
}

// The Home Screen shortcut and dayplan://find focus the list's search bar.
fn install_find_shortcut(sc: Scene) {
    let find = move |route: &str| {
        if route != Smart::Find.key() {
            return false;
        }
        focus_find(sc);
        true
    };
    let token = day_core::register_nav_fallback(day_core::NavController {
        push: Box::new(find),
        enter: Box::new(find),
        pop: Box::new(|_| false),
        current: Box::new(String::new),
        segments: Box::new(Vec::new),
        depth: 0,
        layer: Box::new(|| 0),
        active: Box::new(|| true),
    });
    sc.owner.on_cleanup(move || day_core::unregister_nav(token));
}

#[derive(Clone, Copy)]
struct Selection(Scene);
impl Binding<Option<String>> for Selection {
    fn read(&self) -> Option<String> {
        self.0.scope.get()
    }
    fn peek(&self) -> Option<String> {
        self.0.scope.get_untracked()
    }
    fn write(&self, v: Option<String>) {
        if self.peek() != v {
            self.0.tag_filter.set(String::new());
            self.0.selected.set(None);
            self.0.query.set(String::new());
            self.0.scope.set(v);
        }
    }
}
pub fn shell(sc: Scene, prefs: day_piece_settings::Prefs) -> impl Piece {
    install_find_shortcut(sc);
    let smart_row = move |route: Smart| {
        let k = route.key();
        let (title, icon, tint) = smart(&k);
        item(k.to_string(), title)
            .icon(icon)
            .icon_tint(tint)
            .badge(move || {
                let today = sc.today.get();
                let n = sc
                    .library
                    .with(|l| l.values().filter(|d| in_scope(d, &k, l, &today)).count());
                if n > 0 && matches!(k.as_str(), "today" | "inbox") {
                    day::format_decimal(n as f64, 0)
                } else {
                    String::new()
                }
            })
    };
    let nav = nav(Selection(sc))
        .style(NavStyle::Sidebar)
        .refreshable(
            move || sc.busy.get() && sc.account.with(Option::is_some),
            move || crate::accounts::sync(sc),
        )
        .content_list(
            ContentList::new(move || middle(sc))
                .width(370.0)
                .only_for(|k: &Option<String>| is_planner_list(k.as_deref()))
                .detail_for(sc.selected)
                .detail_title(move || {
                    sc.library.with(|l| {
                        sc.selected
                            .get()
                            .and_then(|id| l.get(&id).map(name))
                            .unwrap_or_else(|| res::str::details().format())
                    })
                }),
        )
        .section(
            res::str::workspace(),
            (
                smart_row(Smart::Inbox),
                smart_row(Smart::Today),
                smart_row(Smart::Upcoming),
                smart_row(Smart::Anytime),
                smart_row(Smart::Someday),
                smart_row(Smart::Logbook),
            ),
        )
        .items(nav_items(
            move || {
                sc.library.with(|l| {
                    let mut entries = Vec::new();
                    for p in l.values().filter(|p| {
                        matches!(p.kind, Kind::List | Kind::Group)
                            && !p.flag("trash")
                            && !p.flag("done")
                    }) {
                        let area = l
                            .get(p.get("parent"))
                            .filter(|a| a.kind == Kind::Group && !a.flag("trash"));
                        let group = if p.kind == Kind::Group {
                            name(p)
                        } else {
                            area.map(name).unwrap_or_default()
                        };
                        entries.push((group, p.kind == Kind::List, name(p), p.id.clone()));
                    }
                    entries.sort();
                    entries
                })
            },
            |(_, project, title, id): &(String, bool, String, String)| {
                item(id.clone(), title.clone())
                    .icon(if *project {
                        res::vectors::project
                    } else {
                        res::vectors::stack
                    })
                    .icon_tint(color("slate"))
            },
        ))
        .section(
            res::str::tags(),
            nav_items(
                move || {
                    sc.library.with(|l| {
                        l.values()
                            .filter(|d| !d.flag("trash"))
                            .flat_map(Document::tags)
                            .collect::<BTreeSet<_>>()
                            .into_iter()
                            .collect::<Vec<_>>()
                    })
                },
                |tag: &String| {
                    item(format!("tag:{tag}"), tag.clone())
                        .icon(res::vectors::tag)
                        .icon_tint(color("mint"))
                },
            ),
        )
        .section(
            res::str::tools(),
            (
                smart_row(Smart::Trash),
                item("calendars".to_owned(), res::str::calendars())
                    .icon(res::vectors::calendar)
                    .page(move || crate::calendar::page(sc)),
                item("organize".to_string(), res::str::organize())
                    .icon(res::vectors::stack)
                    .page(move || organize::page(sc)),
                item("servers".to_string(), res::str::servers())
                    .icon(res::vectors::cloud)
                    .page(|| day_piece_settings::group_page_of("webdav")),
                prefs.nav_item(Some("settings".to_owned())),
            ),
        )
        .destination(move |_: &Option<String>| editor::editor(sc))
        .id(day::id!(nav));
    // Failures show in the status line at the foot of the window, away from the focus.
    watch(
        move || sc.message.get(),
        move |message, _| {
            if !message.is_empty() {
                announce(message);
            }
        },
    );
    column((
        nav.grow(Dimension::Both),
        crate::reminders::banner(sc),
        when(
            move || !sc.message.get().is_empty(),
            move || label(move || sc.message.get()).padding(Space::S),
        ),
    ))
    .grow(Dimension::Both)
}
