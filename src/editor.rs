// Copyright © The Daybrite Project
// SPDX-License-Identifier: GPL-2.0-or-later
use crate::{
    model::{Document, Kind, tag_name},
    res,
    scene::{Field, Scene, name},
};
use day::{datetime::DayDate, prelude::*};

pub fn palette(sc: Scene, id: &str) -> impl Piece + use<> {
    let options = [
        ("iris", res::str::iris()),
        ("mint", res::str::mint()),
        ("rose", res::str::rose()),
        ("amber", res::str::amber()),
        ("blue", res::str::blue()),
        ("slate", res::str::slate()),
    ]
    .map(|(k, v)| (k.to_string(), v));
    let binding = sc.binding(
        id,
        "color",
        |v| {
            if v.is_empty() {
                "iris".into()
            } else {
                v.into()
            }
        },
        |s| s,
    );
    labeled(
        res::str::color(),
        picker(binding, options).id(day::id!(item_color)),
    )
}

pub fn parent(sc: Scene, id: &str, kind: Kind) -> impl Piece + use<> {
    let group = kind == Kind::Group;
    labeled(
        if group {
            res::str::group()
        } else {
            res::str::list()
        },
        picker(sc.field(id, "parent"), move || {
            let mut options = sc.library.with(|l| {
                l.values()
                    .filter(|d| {
                        (d.kind == kind || !group && d.kind == Kind::Group) && !d.flag("trash")
                    })
                    .map(|d| (d.id.clone(), name(d)))
                    .collect::<Vec<_>>()
            });
            options.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
            options.insert(
                0,
                (
                    String::new(),
                    if group {
                        res::str::no_group()
                    } else {
                        res::str::no_project()
                    }
                    .format(),
                ),
            );
            options
        })
        .id(day::id!(parent_picker)),
    )
}
#[derive(Clone)]
struct When {
    field: Field<String>,
    today: Signal<String>,
}
impl When {
    fn choice(value: &str, today: &str) -> u8 {
        match value {
            "" => 0,
            "anytime" => 1,
            "someday" => 4,
            v if v == today => 2,
            v if v.strip_prefix("evening:") == Some(today) => 3,
            _ => 5,
        }
    }
}
impl Binding<u8> for When {
    fn read(&self) -> u8 {
        Self::choice(&self.field.read(), &self.today.get())
    }
    fn peek(&self) -> u8 {
        Self::choice(&self.field.peek(), &self.today.get_untracked())
    }
    fn write(&self, choice: u8) {
        let today = self.today.get_untracked();
        let value = match choice {
            0 => String::new(),
            1 => "anytime".into(),
            2 => today,
            3 => format!("evening:{today}"),
            4 => "someday".into(),
            _ => crate::scene::tomorrow(&today),
        };
        self.field.write(value);
    }
    fn write_teardown(&self, _: u8) {}
}

#[derive(Clone)]
struct Deadline(Field<String>);
impl Binding<bool> for Deadline {
    fn read(&self) -> bool {
        !self.0.read().is_empty()
    }
    fn peek(&self) -> bool {
        !self.0.peek().is_empty()
    }
    fn write(&self, enabled: bool) {
        self.0.write(if enabled {
            DayDate::today_local().to_string()
        } else {
            String::new()
        });
    }
    fn write_teardown(&self, _: bool) {}
}

fn parse_when(text: &str, today: DayDate) -> Option<String> {
    let query = text.trim().to_lowercase();
    if let Some(date) = DayDate::parse_iso(&query) {
        return Some(date.to_string());
    }
    let day = today.to_epoch_days();
    for (message, value) in [
        (res::str::today(), today.to_string()),
        (
            res::str::tomorrow(),
            DayDate::from_epoch_days(day + 1).to_string(),
        ),
        (res::str::evening(), format!("evening:{today}")),
        (res::str::anytime(), "anytime".into()),
        (res::str::someday(), "someday".into()),
    ] {
        if query == message.format().to_lowercase() {
            return Some(value);
        }
    }
    let words = [
        res::str::monday(),
        res::str::tuesday(),
        res::str::wednesday(),
        res::str::thursday(),
        res::str::friday(),
        res::str::saturday(),
        res::str::sunday(),
    ];
    let weekday = (day + 3).rem_euclid(7);
    let target = words
        .iter()
        .position(|s| s.format().to_lowercase() == query)? as i64;
    Some(DayDate::from_epoch_days(day + (target - weekday - 1).rem_euclid(7) + 1).to_string())
}

fn typed_when(sc: Scene, id: Signal<String>) -> impl Piece {
    let query = Signal::new(String::new());
    let apply = move || {
        if let Some(value) = parse_when(&query.get_untracked(), DayDate::today_local()) {
            sc.edit(&id.get_untracked(), "day", value);
            if sc.message.get_untracked().is_empty() {
                query.set(String::new());
            }
        } else {
            sc.message.set(res::str::date_hint().format());
        }
    };
    row((
        text_field(query)
            .placeholder(res::str::date_hint())
            .a11y(|a| a.label(res::str::type_date()))
            .on_submit(apply)
            .id(day::id!(typed_when))
            .grow(Dimension::Width),
        button(res::str::apply_date())
            .plain()
            .enabled(move || !query.get().trim().is_empty())
            .action(apply),
    ))
    .spacing(Space::S)
}
#[derive(Clone)]
struct RegularSchedule {
    sc: Scene,
    id: String,
}
impl Binding<bool> for RegularSchedule {
    fn peek(&self) -> bool {
        !self.sc.field(&self.id, "anchor").peek().is_empty()
    }
    fn write_teardown(&self, _: bool) {}

    fn read(&self) -> bool {
        !self.sc.field(&self.id, "anchor").read().is_empty()
    }
    fn write(&self, value: bool) {
        let anchor = self
            .sc
            .library
            .with_untracked(|l| l.get(&self.id).and_then(|d| d.start()).map(str::to_owned))
            .unwrap_or_else(crate::scene::today);
        self.sc.edit(
            &self.id,
            "anchor",
            if value { anchor } else { String::new() },
        );
    }
}
pub fn schedule(sc: Scene, key: &str, is_task: bool) -> impl Piece + use<> {
    let id = Signal::new(key.to_owned());
    let selection = When {
        field: sc.field(key, "day"),
        today: sc.today,
    };
    let due = sc.field(key, "due");
    section((
        labeled(
            res::str::when_label(),
            picker(
                selection.clone(),
                [
                    (0, res::str::unscheduled()),
                    (1, res::str::anytime()),
                    (2, res::str::today()),
                    (3, res::str::evening()),
                    (4, res::str::someday()),
                    (5, res::str::choose_date()),
                ],
            )
            .id(day::id!(item_when)),
        ),
        when_date(sc, id, selection),
        typed_when(sc, id),
        labeled(
            res::str::schedule(),
            toggle(Deadline(due.clone())).id(day::id!(schedule)),
        ),
        when(
            move || !due.read().is_empty(),
            move || {
                labeled(
                    res::str::due(),
                    date_picker(sc.binding(
                        &id.get(),
                        "due",
                        |s| DayDate::parse_iso(s).unwrap_or_default(),
                        |d| d.to_string(),
                    ))
                    .id(day::id!(item_due)),
                )
            },
        ),
        when(
            move || is_task,
            move || {
                labeled(
                    res::str::repeat_rule(),
                    picker(
                        sc.field(&id.get(), "repeat"),
                        [
                            (String::new(), res::str::no_repeat()),
                            ("daily".into(), res::str::daily()),
                            ("weekly".into(), res::str::weekly()),
                            ("monthly".into(), res::str::monthly()),
                            ("yearly".into(), res::str::yearly()),
                        ],
                    )
                    .id(day::id!(item_repeat)),
                )
            },
        ),
        when(
            move || is_task && !sc.field(&id.get(), "repeat").read().is_empty(),
            move || {
                column((
                    labeled(
                        res::str::regular_schedule(),
                        toggle(RegularSchedule { sc, id: id.get() }).id(day::id!(regular_schedule)),
                    ),
                    label(res::str::regular_schedule_hint()).secondary(),
                ))
            },
        ),
    ))
}

fn when_date(sc: Scene, id: Signal<String>, selection: When) -> impl Piece {
    when(
        move || selection.read() == 5 || selection.read() == 2,
        move || {
            labeled(
                res::str::start_date(),
                date_picker(sc.binding(
                    &id.get(),
                    "day",
                    |s| DayDate::parse_iso(s).unwrap_or_else(DayDate::today_local),
                    |d| d.to_string(),
                ))
                .id(day::id!(item_start)),
            )
        },
    )
}

fn heading_picker(sc: Scene, key: &str) -> impl Piece + use<> {
    let id = Signal::new(key.to_owned());
    let options = move || {
        sc.library.with(|l| {
            let mut rows = vec![(String::new(), res::str::no_heading().format())];
            if let Some(task) = l.get(&id.get()) {
                rows.extend(
                    l.values()
                        .filter(|h| {
                            h.kind == Kind::Heading
                                && !h.flag("trash")
                                && h.get("parent") == task.get("parent")
                        })
                        .map(|h| (h.id.clone(), name(h))),
                );
            }
            rows
        })
    };
    when(
        move || options().len() > 1,
        move || {
            labeled(
                res::str::heading(),
                picker(sc.field(&id.get(), "heading"), options).id(day::id!(item_heading)),
            )
        },
    )
}
fn tags(sc: Scene, id: &str) -> impl Piece + use<> {
    let input = Signal::new(String::new());
    let id = Signal::new(id.to_owned());
    let add = move || {
        let tag = tag_name(&input.get_untracked());
        if !tag.is_empty() {
            sc.edit(&id.get_untracked(), &format!("tag:{tag}"), "1".into());
            if sc.message.get_untracked().is_empty() {
                input.set(String::new());
            }
        }
    };
    section((
        each(
            items(
                move || {
                    sc.library
                        .with(|l| l.get(&id.get()).map(Document::tags).unwrap_or_default())
                },
                Clone::clone,
            ),
            move |s| {
                button(move || res::str::remove_tag(s.get()).format()).action(move || {
                    sc.edit(&id.get_untracked(), &format!("tag:{}", s.get()), "0".into())
                })
            },
        ),
        row((
            text_field(input)
                .placeholder(res::str::tag_hint())
                .a11y(|a| a.label(res::str::tag_hint()))
                .id(day::id!(tag_input))
                .on_submit(add)
                .grow(Dimension::Width),
            button(res::str::add_tag())
                .id(day::id!(add_tag))
                .action(add),
        ))
        .spacing(Space::S),
    ))
    .title(res::str::tags())
}
fn steps(sc: Scene, id: &str) -> impl Piece + use<> {
    let input = Signal::new(String::new());
    let parent = Signal::new(id.to_owned());
    let add = move || {
        let s = input.get_untracked();
        if !s.trim().is_empty()
            && sc
                .create(Kind::Step, s.trim().into(), &parent.get_untracked())
                .is_some()
        {
            input.set(String::new());
        }
    };
    section((
        each(
            items(
                move || {
                    sc.library.with(|l| {
                        let mut steps = l
                            .values()
                            .filter(|d| {
                                d.kind == Kind::Step
                                    && d.get("parent") == parent.get()
                                    && !d.flag("trash")
                            })
                            .collect::<Vec<_>>();
                        steps.sort_by_key(|d| {
                            (d.get("created").parse::<u64>().unwrap_or_default(), &d.id)
                        });
                        steps.into_iter().map(|d| d.id.clone()).collect::<Vec<_>>()
                    })
                },
                Clone::clone,
            ),
            move |s| {
                let id = s.get();
                row((
                    toggle(sc.flag(&id, "done")).a11y(|a| a.label(res::str::done())),
                    text_field(sc.field(&id, "title"))
                        .a11y(|a| a.label(res::str::step_title()))
                        .grow(Dimension::Width),
                    button(res::str::remove_step())
                        .image(ImageName::from(res::vectors::minus))
                        .icon_only()
                        .action(move || sc.edit(&s.get(), "trash", "1".into())),
                ))
                .spacing(Space::S)
            },
        ),
        row((
            text_field(input)
                .placeholder(res::str::step_hint())
                .a11y(|a| a.label(res::str::new_step()))
                .id(day::id!(step_input))
                .on_submit(add)
                .grow(Dimension::Width),
            button(res::str::add_step())
                .id(day::id!(add_step))
                .action(add),
        ))
        .spacing(Space::S),
    ))
    .title(res::str::steps())
}

fn versions(sc: Scene, id: &str, key: &'static str) -> impl Piece + use<> {
    let id = Signal::new(id.to_owned());
    let values = move || {
        sc.library.with(|l| {
            l.get(&id.get())
                .map(|d| d.alternatives(key))
                .unwrap_or_default()
        })
    };
    when(
        move || values().len() > 1,
        move || {
            section((each(items(values, Clone::clone), move |s| {
                column((
                    label(move || s.get()),
                    button(res::str::use_version())
                        .action(move || sc.edit(&id.get_untracked(), key, s.get())),
                ))
                .align(HAlign::Leading)
            }),))
            .title(res::str::alternate_versions())
        },
    )
}

fn form_for(sc: Scene, id: &str) -> impl Piece + use<> {
    let id = Signal::new(id.to_owned());
    let k = id.get_untracked();
    let is_task = sc
        .library
        .with_untracked(|l| l.get(&k).is_some_and(|d| d.kind == Kind::Task));
    let preview = Signal::new(false);
    let trashed = move || {
        sc.library
            .with(|l| l.get(&id.get()).is_some_and(|d| d.flag("trash")))
    };
    scroll(
        form((
            section((
                labeled(
                    res::str::title(),
                    text_field(sc.field(&k, "title")).id(day::id!(item_title)),
                ),
                when(
                    move || !preview.get(),
                    move || {
                        text_area(sc.field(&id.get(), "body"))
                            .placeholder(res::str::body_hint())
                            .a11y(|a| a.label(res::str::body()))
                            .min_lines(3)
                            .max_lines(14)
                            .id(day::id!(item_body))
                    },
                ),
                when(
                    move || preview.get(),
                    move || markdown(move || sc.field(&id.get(), "body").read()).selectable_text(),
                ),
                when(
                    move || {
                        sc.library
                            .with(|l| l.get(&id.get()).is_some_and(|d| !d.get("body").is_empty()))
                    },
                    move || {
                        button(move || {
                            if preview.get() {
                                res::str::edit_note().format()
                            } else {
                                res::str::preview_note().format()
                            }
                        })
                        .plain()
                        .id(day::id!(preview_notes))
                        .action(move || preview.update(|v| *v = !*v))
                    },
                ),
                versions(sc, &k, "title"),
                versions(sc, &k, "body"),
            ))
            .title(if is_task {
                res::str::task()
            } else {
                res::str::note()
            }),
            section((
                when(
                    move || is_task,
                    move || {
                        labeled(
                            res::str::done(),
                            toggle(sc.flag(&id.get(), "done")).id(day::id!(item_done)),
                        )
                    },
                ),
                parent(sc, &k, Kind::List),
                heading_picker(sc, &k),
                palette(sc, &k),
            ))
            .title(res::str::details()),
            schedule(sc, &k, is_task),
            when(
                move || is_task,
                move || crate::reminders::controls(sc, &id.get()),
            ),
            steps(sc, &k),
            tags(sc, &k),
            when(
                move || is_task && !sc.flag(&id.get(), "done").read() && !trashed(),
                move || {
                    button(res::str::cancel_task())
                        .action(move || sc.edit(&id.get(), "done", "cancelled".into()))
                },
            ),
            section((button(move || {
                if trashed() {
                    res::str::restore()
                } else {
                    res::str::move_trash()
                }
                .format()
            })
            .id(day::id!(item_trash))
            .action(move || {
                sc.edit(
                    &id.get_untracked(),
                    "trash",
                    if trashed() { "0" } else { "1" }.into(),
                );
                if sc.message.get_untracked().is_empty() {
                    sc.selected.set(None);
                }
            }),)),
        ))
        .padding(Space::M),
    )
}
fn collection_form(sc: Scene, key: &str, kind: Kind) -> impl Piece + use<> {
    let id = Signal::new(key.to_owned());
    scroll(
        form((
            labeled(
                res::str::title(),
                text_field(sc.field(key, "title")).id(day::id!(collection_title)),
            ),
            when(
                move || kind == Kind::List,
                move || {
                    section((
                        crate::organize::project_details(sc, id.get()),
                        parent(sc, &id.get(), Kind::Group),
                        labeled(res::str::done(), toggle(sc.flag(&id.get(), "done"))),
                        schedule(sc, &id.get(), true),
                    ))
                },
            ),
            tags(sc, key),
            when(
                move || kind == Kind::List,
                move || {
                    button(res::str::cancel_project())
                        .action(move || sc.edit(&id.get(), "done", "cancelled".into()))
                },
            ),
            button(move || {
                if sc.flag(&id.get(), "trash").read() {
                    res::str::restore().format()
                } else {
                    res::str::move_trash().format()
                }
            })
            .action(move || {
                let flag = sc.flag(&id.get(), "trash");
                flag.write(!flag.peek());
            }),
        ))
        .padding(Space::M),
    )
}

pub fn editor(sc: Scene) -> impl Piece + use<> {
    column((
        when(
            move || sc.selected.get().is_none(),
            move || {
                column((
                    spacer(),
                    vector(res::vectors::planner_mark)
                        .decorative()
                        .frame(84.0, 84.0),
                    label(res::str::choose_item())
                        .font(Font::Title)
                        .a11y(|a| a.role(Role::Heading(1))),
                    label(res::str::empty_detail()).secondary(),
                    spacer(),
                ))
                .spacing(Space::M)
                .padding(Space::XL)
                .grow(Dimension::Both)
            },
        ),
        keyed(
            move || sc.selected.get(),
            move |id| match sc.library.with_untracked(|l| l.get(id).map(|d| d.kind)) {
                Some(kind @ (Kind::Group | Kind::List)) => collection_form(sc, id, kind).any(),
                _ => form_for(sc, id).any(),
            },
        ),
    ))
    .grow(Dimension::Both)
}
