// Copyright © The Daybrite Project
// SPDX-License-Identifier: GPL-2.0-or-later
use crate::{
    database::{Account, Database},
    model::{Document, Kind, Library, in_scope},
    res,
};
use day::prelude::*;
use std::rc::Rc;

#[derive(Clone, Default, PartialEq)]
pub struct Draft {
    pub title: String,
    pub notes: String,
    pub checklist: String,
}

#[derive(Clone, Copy)]
pub struct Scene {
    pub owner: day::reactive::Scope,
    pub db: Signal<Rc<Database>>,
    pub library: Signal<Library>,
    pub scope: Signal<Option<String>>,
    pub selected: Signal<Option<String>>,
    pub query: Signal<String>,
    pub incoming: Signal<Option<Draft>>,
    pub tag_filter: Signal<String>,
    pub message: Signal<String>,
    pub today: Signal<String>,
    pub account: Signal<Option<Account>>,
    pub busy: Signal<bool>,
    pub password: Signal<Option<String>>,
    pub schedule: Signal<day_sync::schedule::Schedule>,
    pub sync_message: Signal<String>,
    pub due_reminder: Signal<Option<(String, String)>>,
}

pub fn today() -> String {
    day::datetime::DayDate::today_local().to_string()
}

pub fn tomorrow(date: &str) -> String {
    let date =
        day::datetime::DayDate::parse_iso(date).unwrap_or_else(day::datetime::DayDate::today_local);
    day::datetime::DayDate::from_epoch_days(date.to_epoch_days() + 1).to_string()
}

pub fn name(d: &Document) -> String {
    if !d.get("title").trim().is_empty() {
        return d.get("title").into();
    }
    match d.kind {
        Kind::Note => res::str::untitled_note(),
        Kind::Task => res::str::untitled_task(),
        Kind::Group => res::str::untitled_group(),
        Kind::List => res::str::untitled_list(),
        Kind::Step => res::str::untitled_step(),
        Kind::Heading => res::str::heading(),
        Kind::Calendar => res::str::calendars(),
    }
    .format()
}

pub fn color(code: &str) -> Color {
    Color::hex(match code {
        "mint" => 0x248772,
        "amber" => 0xBD701B,
        "blue" => 0x3979B8,
        "rose" => 0xC45972,
        "slate" => 0x738396,
        _ => 0x7965BE,
    })
}

impl Scene {
    pub fn open(db: Database) -> Result<Self, day_persistence::DbError> {
        let library = db.load()?;
        let account = db.account()?;
        Ok(Self {
            owner: day::reactive::Scope::current(),
            db: Signal::new(Rc::new(db)),
            library: Signal::new(library),
            scope: Signal::new(Some("inbox".into())),
            selected: Signal::new(None),
            query: Signal::new(String::new()),
            incoming: Signal::new(None),
            tag_filter: Signal::new(String::new()),
            message: Signal::new(String::new()),
            today: Signal::new(today()),
            account: Signal::new(account),
            busy: Signal::new(false),
            password: Signal::new(None),
            schedule: Signal::new(day_sync::schedule::Schedule::default()),
            sync_message: Signal::new(String::new()),
            due_reminder: Signal::new(None),
        })
    }
    pub fn accept(self, d: Document) {
        if self
            .library
            .with_untracked(|lib| lib.get(&d.id) != Some(&d))
        {
            self.library.update(|lib| {
                lib.insert(d.id.clone(), d);
            });
        }
    }
    pub fn advance_regular(self) {
        use day::datetime::DayDate;
        let today = DayDate::today_local();
        let ids = self.library.with_untracked(|lib| {
            lib.values()
                .filter(|d| {
                    d.fixed()
                        && !d.flag("trash")
                        && !d.flag("done")
                        && d.start()
                            .and_then(DayDate::parse_iso)
                            .or_else(|| DayDate::parse_iso(d.get("anchor")))
                            .is_some_and(|day| day <= today)
                })
                .map(|d| d.id.clone())
                .collect::<Vec<_>>()
        });
        for id in ids {
            match self.db.get_untracked().regular(&id, today) {
                Ok(changed) => {
                    if !changed.is_empty() {
                        self.schedule.update(day_sync::schedule::Schedule::edited);
                    }
                    for d in changed {
                        self.accept(d);
                    }
                }
                Err(_) => self.message.set(res::str::edit_failed().format()),
            }
        }
    }

    pub fn edit(self, id: &str, k: &str, v: String) {
        let db = self.db.get_untracked();
        let result = if k == "done"
            && self.library.with_untracked(|l| {
                l.get(id)
                    .is_some_and(|d| matches!(d.kind, Kind::Task | Kind::List))
            }) {
            if v == "cancelled" {
                db.finish(id, &v, day::datetime::DayDate::today_local())
            } else {
                db.complete(id, v == "1", day::datetime::DayDate::today_local())
            }
        } else {
            db.edit(id, &[(k.into(), v)]).map(|d| vec![d])
        };
        match result {
            Ok(docs) => {
                for d in docs {
                    self.accept(d);
                }
                self.schedule.update(day_sync::schedule::Schedule::edited);
                self.message.set(String::new());
            }
            Err(_) => self.message.set(res::str::edit_failed().format()),
        }
    }
    pub fn create(self, kind: Kind, title: String, parent: &str) -> Option<String> {
        self.create_with(kind, title, parent, "", "")
    }
    fn create_with(
        self,
        kind: Kind,
        title: String,
        parent: &str,
        body: &str,
        steps: &str,
    ) -> Option<String> {
        let scope = self.scope.get_untracked().unwrap_or_default();
        let mut fields = vec![
            ("title".into(), title),
            (
                "created".into(),
                day::datetime::now_epoch_millis().to_string(),
            ),
        ];
        if !body.is_empty() {
            fields.push(("body".into(), body.to_owned()));
        }
        if !parent.is_empty() {
            fields.push(("parent".into(), parent.into()));
        }
        if matches!(kind, Kind::Task | Kind::Note) {
            match scope.as_str() {
                "today" => fields.push(("day".into(), self.today.get_untracked())),
                "upcoming" => fields.push(("day".into(), tomorrow(&self.today.get_untracked()))),
                "anytime" | "someday" => fields.push(("day".into(), scope.clone())),
                t if t.starts_with("tag:") => fields.push((t.into(), "1".into())),
                _ => {}
            }
        }
        match self.db.get_untracked().capture(kind, &fields, steps) {
            Ok((d, children)) => {
                for child in children {
                    self.accept(child);
                }
                let id = d.id.clone();
                self.accept(d);
                self.schedule.update(day_sync::schedule::Schedule::edited);
                self.message.set(String::new());
                Some(id)
            }
            Err(_) => {
                self.message.set(res::str::edit_failed().format());
                None
            }
        }
    }
    pub fn save_calendar(self, id: Option<String>, title: String, data: String) {
        let fields = [("title".into(), title), ("ical".into(), data)];
        let db = self.db.get_untracked();
        let result = match id {
            Some(id) => db.edit(&id, &fields),
            None => db.create(Kind::Calendar, &fields),
        };
        match result {
            Ok(d) => {
                self.accept(d);
                self.schedule.update(day_sync::schedule::Schedule::edited);
                self.message.set(String::new());
            }
            Err(_) => self.message.set(res::str::edit_failed().format()),
        }
    }
    pub fn new_item(self, kind: Kind, title: String) {
        if let Some(id) = self.capture_item(kind, title, "", "") {
            self.selected.set(Some(id));
        }
    }
    pub fn capture_item(
        self,
        kind: Kind,
        title: String,
        body: &str,
        steps: &str,
    ) -> Option<String> {
        let scope = self.scope.get_untracked().unwrap_or_default();
        let parent = self.library.with_untracked(|lib| {
            lib.get(&scope)
                .filter(|d| matches!(d.kind, Kind::List | Kind::Group) && !d.flag("trash"))
                .map(|d| d.id.clone())
                .unwrap_or_default()
        });
        if let Some(id) = self.create_with(kind, title, &parent, body, steps) {
            self.query.set(String::new());
            if matches!(
                scope.as_str(),
                "trash" | "logbook" | "organize" | "servers" | "settings" | "calendars"
            ) || scope.is_empty()
            {
                self.scope.set(Some("inbox".into()));
            }
            return Some(id);
        }
        None
    }
    pub fn list_scope(self) -> String {
        if self.query.with(|q| q.trim().is_empty()) {
            self.scope.get().unwrap_or_default()
        } else {
            "find".into()
        }
    }

    pub fn can_capture(self) -> bool {
        !matches!(self.list_scope().as_str(), "logbook" | "trash" | "find")
    }

    pub fn visible(self) -> Vec<Document> {
        let scope = self.list_scope();
        let query = self.query.get().trim().to_lowercase();
        let today = self.today.get();
        let filter = if scope == "find" {
            String::new()
        } else {
            self.tag_filter.get()
        };
        let order = format!("order:{scope}");
        self.library.with(|l| {
            let mut matching_parents = std::collections::BTreeSet::new();
            if scope == "find" && !query.is_empty() {
                for d in l.values().filter(|d| !d.flag("trash")) {
                    if d.get("title").to_lowercase().contains(&query)
                        || d.tags().iter().any(|t| t.contains(&query))
                    {
                        match d.kind {
                            Kind::Step => {
                                matching_parents.insert(d.get("parent"));
                            }
                            Kind::Group | Kind::List | Kind::Heading => {
                                matching_parents.insert(d.id.as_str());
                            }
                            _ => {}
                        }
                    }
                }
            }
            let mut docs: Vec<_> = l
                .values()
                .filter(|d| {
                    in_scope(d, &scope, l, &today)
                        && (filter.is_empty() || crate::model::tagged(d, &filter, l))
                        && (query.is_empty()
                            || [d.get("title"), d.get("body")]
                                .iter()
                                .any(|s| s.to_lowercase().contains(&query))
                            || d.tags().iter().any(|s| s.contains(&query))
                            || (scope == "find"
                                && (matching_parents.contains(d.id.as_str())
                                    || matching_parents.contains(d.get("parent"))
                                    || matching_parents.contains(d.get("heading"))
                                    || l.get(d.get("parent")).is_some_and(|p| {
                                        matching_parents.contains(p.get("parent"))
                                    }))))
                })
                .cloned()
                .collect();
            docs.sort_by_cached_key(|d| {
                (
                    self.section(d, &scope, &today, l),
                    d.get(&order).parse::<i64>().unwrap_or(i64::MAX),
                    d.get("created").parse::<i64>().unwrap_or_default(),
                    name(d).to_lowercase(),
                    d.id.clone(),
                )
            });
            if scope == "logbook" {
                docs.sort_by(|a, b| b.get("logged").cmp(a.get("logged")));
            }
            docs
        })
    }
    pub fn reorder(self, from: usize, to: usize) {
        let visible = self.visible();
        let (Some(source), Some(target)) = (visible.get(from), visible.get(to)) else {
            return;
        };
        let scope = self.scope.get_untracked().unwrap_or_default();
        if from == to || !self.can_reorder() {
            return;
        }
        let today = self.today.get_untracked();
        let mut ids = self.library.with_untracked(|l| {
            let section = self.section(source, &scope, &today, l);
            if section != self.section(target, &scope, &today, l) {
                return Vec::new();
            }
            visible
                .iter()
                .filter(|d| self.section(d, &scope, &today, l) == section)
                .map(|d| d.id.clone())
                .collect::<Vec<_>>()
        });
        let (Some(a), Some(b)) = (
            ids.iter().position(|id| id == &source.id),
            ids.iter().position(|id| id == &target.id),
        ) else {
            return;
        };
        let moved = ids.remove(a);
        ids.insert(b, moved);
        match self
            .db
            .get_untracked()
            .reorder(&format!("order:{scope}"), &ids)
        {
            Ok(docs) => {
                self.library.update(|lib| {
                    for d in docs {
                        lib.insert(d.id.clone(), d);
                    }
                });
                self.schedule.update(day_sync::schedule::Schedule::edited);
            }
            Err(_) => self.message.set(res::str::edit_failed().format()),
        }
    }
    pub fn can_reorder(self) -> bool {
        self.query.get().is_empty()
            && self.tag_filter.get().is_empty()
            && self.scope.get().is_some_and(|s| {
                crate::model::valid_id(&s)
                    || matches!(
                        s.as_str(),
                        "inbox" | "today" | "upcoming" | "anytime" | "someday"
                    )
            })
    }
    pub fn section(self, d: &Document, scope: &str, today: &str, library: &Library) -> String {
        match scope {
            "today" if d.evening(today) => res::str::evening().format(),
            "upcoming" => d.upcoming(today).unwrap_or_default().into(),
            "logbook" => d.get("logged").into(),
            "anytime" | "someday" => library
                .get(d.get("parent"))
                .filter(|p| !p.flag("trash"))
                .map(name)
                .unwrap_or_default(),
            _ if d.get("parent") == scope => library
                .get(d.get("heading"))
                .filter(|h| h.kind == Kind::Heading && !h.flag("trash") && h.get("parent") == scope)
                .map(name)
                .unwrap_or_default(),
            _ => String::new(),
        }
    }
    pub fn field(self, id: &str, k: &str) -> Field<String> {
        self.binding(id, k, str::to_owned, |s| s)
    }
    pub fn flag(self, id: &str, k: &str) -> Field<bool> {
        self.binding(
            id,
            k,
            |s| matches!(s, "1" | "cancelled"),
            |v| if v { "1" } else { "0" }.into(),
        )
    }
    pub fn binding<T: Clone + 'static>(
        self,
        id: &str,
        k: &str,
        decode: fn(&str) -> T,
        encode: fn(T) -> String,
    ) -> Field<T> {
        Field {
            sc: self,
            id: id.into(),
            key: k.into(),
            decode,
            encode,
        }
    }
}
#[derive(Clone)]
pub struct Field<T> {
    sc: Scene,
    id: String,
    key: String,
    decode: fn(&str) -> T,
    encode: fn(T) -> String,
}
impl<T: Clone + 'static> Binding<T> for Field<T> {
    fn read(&self) -> T {
        self.sc
            .library
            .with(|l| (self.decode)(l.get(&self.id).map_or("", |d| d.get(&self.key))))
    }
    fn peek(&self) -> T {
        self.sc
            .library
            .with_untracked(|l| (self.decode)(l.get(&self.id).map_or("", |d| d.get(&self.key))))
    }
    fn write(&self, v: T) {
        self.sc.edit(&self.id, &self.key, (self.encode)(v));
    }
    // Controls may be disposed when navigating after a sync. Every live write is already durable.
    fn write_teardown(&self, _: T) {}
}
