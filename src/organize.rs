// Copyright © The Daybrite Project
// SPDX-License-Identifier: GPL-2.0-or-later
use crate::{
    editor::{palette, parent},
    model::Kind,
    res,
    scene::Scene,
};
use day::prelude::*;
fn create_row(sc: Scene, kind: Kind) -> impl Piece {
    let draft = Signal::new(String::new());
    let add = move || {
        let v = draft.get_untracked();
        if !v.trim().is_empty() && sc.create(kind, v.trim().to_owned(), "").is_some() {
            draft.set(String::new());
        }
    };
    row((
        text_field(draft)
            .placeholder(if kind == Kind::Group {
                res::str::group_name()
            } else {
                res::str::list_name()
            })
            .a11y(move |a| {
                a.label(if kind == Kind::Group {
                    res::str::group_name()
                } else {
                    res::str::list_name()
                })
            })
            .id(if kind == Kind::Group {
                day::id!(group_name)
            } else {
                day::id!(list_name)
            })
            .on_submit(add)
            .grow(Dimension::Width),
        button(if kind == Kind::Group {
            res::str::new_group()
        } else {
            res::str::new_list()
        })
        .id(if kind == Kind::Group {
            day::id!(new_group)
        } else {
            day::id!(new_list)
        })
        .action(add),
    ))
    .spacing(Space::S)
}
pub fn project_details(sc: Scene, project: String) -> impl Piece {
    let parent_id = Signal::new(project.clone());
    let draft = Signal::new(String::new());
    let add = move || {
        let value = draft.get_untracked();
        if !value.trim().is_empty()
            && sc
                .create(
                    Kind::Heading,
                    value.trim().into(),
                    &parent_id.get_untracked(),
                )
                .is_some()
        {
            draft.set(String::new());
        }
    };
    column((
        text_area(sc.field(&project, "body"))
            .id(day::id!(project_notes))
            .placeholder(res::str::project_notes())
            .a11y(|a| a.label(res::str::project_notes()))
            .min_lines(1),
        each(
            items(
                move || {
                    sc.library.with(|l| {
                        l.values()
                            .filter(|h| {
                                h.kind == Kind::Heading
                                    && h.get("parent") == parent_id.get()
                                    && !h.flag("trash")
                            })
                            .map(|h| h.id.clone())
                            .collect::<Vec<_>>()
                    })
                },
                Clone::clone,
            ),
            move |slot| {
                row((
                    text_field(sc.field(&slot.get(), "title"))
                        .a11y(|a| a.label(res::str::heading()))
                        .grow(Dimension::Width),
                    button(res::str::move_trash())
                        .image(ImageName::from(res::vectors::trash))
                        .icon_only()
                        .action(move || sc.edit(&slot.get(), "trash", "1".into())),
                ))
            },
        ),
        row((
            text_field(draft)
                .id(day::id!(heading_name))
                .placeholder(res::str::heading())
                .a11y(|a| a.label(res::str::heading()))
                .on_submit(add)
                .grow(Dimension::Width),
            button(res::str::new_heading())
                .id(day::id!(new_heading))
                .action(add),
        )),
    ))
    .spacing(Space::S)
}
fn collection(sc: Scene, kind: Kind) -> impl Piece {
    section((
        create_row(sc, kind),
        each(
            items(
                move || {
                    sc.library.with(|l| {
                        let mut rows: Vec<_> = l
                            .values()
                            .filter(|d| d.kind == kind)
                            .map(|d| (d.flag("trash"), d.id.clone()))
                            .collect();
                        rows.sort();
                        rows
                    })
                },
                |a: &(bool, String)| a.1.clone(),
            ),
            move |slot| {
                let id = slot.get().1;
                column((
                    text_field(sc.field(&id, "title")).a11y(move |a| {
                        a.label(if kind == Kind::Group {
                            res::str::group_name()
                        } else {
                            res::str::list_name()
                        })
                    }),
                    palette(sc, &id),
                    when(
                        move || kind == Kind::List,
                        move || parent(sc, &slot.get().1, Kind::Group),
                    ),
                    when(
                        move || kind == Kind::List,
                        move || project_details(sc, slot.get().1),
                    ),
                    button(move || {
                        if slot.get().0 {
                            res::str::restore()
                        } else {
                            res::str::move_trash()
                        }
                        .format()
                    })
                    .action(move || {
                        let (trash, id) = slot.get();
                        sc.edit(&id, "trash", if trash { "0" } else { "1" }.into());
                    }),
                ))
                .align(HAlign::Leading)
                .spacing(Space::S)
                .padding(Space::S)
            },
        ),
    ))
    .title(if kind == Kind::Group {
        res::str::groups()
    } else {
        res::str::lists()
    })
}
pub fn page(sc: Scene) -> impl Piece {
    scroll(
        form((
            label(res::str::organize_intro()).secondary(),
            collection(sc, Kind::Group),
            collection(sc, Kind::List),
        ))
        .padding(Space::L),
    )
}
