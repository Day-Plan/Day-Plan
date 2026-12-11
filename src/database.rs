// Copyright © The Daybrite Project
// SPDX-License-Identifier: GPL-2.0-or-later
//! The same SQLite schema and atomic read/merge/write transaction run on every toolkit.
//! The wire representation retains causal context across launches and offline edits.
use crate::model::{Document, Invalid, Kind, Library, valid_id};
use day::datetime::DayDate;
use day_persistence::{DbError, ModelContainer, Schema, Sqlite, SqliteConnection, Value};

pub struct Database {
    db: ModelContainer,
    actor: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub url: String,
    pub username: String,
    pub folder: Option<String>,
}

fn bad(_: Invalid) -> DbError {
    DbError::driver("planner.invalid_document")
}
fn value(s: &str) -> Value {
    Value::Text(s.to_owned())
}
fn scalar(
    c: &mut dyn SqliteConnection,
    sql: &str,
    args: &[Value],
) -> Result<Option<String>, DbError> {
    let mut found = None;
    c.query(sql, args, &mut |r| {
        found = Some(r.get(0));
    })?;
    found.map(|v| v.as_text().map(str::to_owned)).transpose()
}
fn read(c: &mut dyn SqliteConnection, id: &str) -> Result<Option<Document>, DbError> {
    scalar(
        c,
        "SELECT json FROM planner_document WHERE id=?",
        &[value(id)],
    )?
    .map(|s| Document::decode(id, s.as_bytes()).map_err(bad))
    .transpose()
}
fn put(c: &mut dyn SqliteConnection, d: &Document) -> Result<(), DbError> {
    let json = String::from_utf8(d.encode().map_err(bad)?)
        .map_err(|_| DbError::driver("planner.encoding"))?;
    c.execute("DELETE FROM planner_receipt WHERE id=?", &[value(&d.id)])?;
    c.execute(
        "INSERT INTO planner_document(id,json) VALUES(?,?)
         ON CONFLICT(id) DO UPDATE SET json=excluded.json",
        &[value(&d.id), Value::Text(json)],
    )?;
    Ok(())
}
fn copy_children(
    c: &mut dyn SqliteConnection,
    actor: &str,
    source: &Document,
    copy: &Document,
    changed: &mut Vec<Document>,
) -> Result<(), DbError> {
    let mut documents = Vec::new();
    c.query(
        "SELECT id,json FROM planner_document WHERE EXISTS (
             SELECT 1 FROM json_each(planner_document.json, '$.fields.parent.tips') WHERE value=?)",
        &[value(&source.id)],
        &mut |r| documents.push((r.get(0), r.get(1))),
    )?;
    for (id, json) in documents {
        let original = Document::decode(id.as_text()?, json.as_text()?.as_bytes()).map_err(bad)?;
        let allowed = match source.kind {
            Kind::List => matches!(original.kind, Kind::Task | Kind::Note | Kind::Heading),
            Kind::Task | Kind::Note => original.kind == Kind::Step,
            _ => false,
        };
        if !allowed || original.get("parent") != source.id || original.flag("trash") {
            continue;
        }
        let id = crate::model::next_id(&copy.id, &original.id);
        if read(c, &id)?.is_some() {
            continue;
        }
        let mut child = original.copy_as(actor, id).map_err(bad)?;
        child.set(actor, "parent", copy.id.clone()).map_err(bad)?;
        if source.kind == Kind::List {
            if !original.get("heading").is_empty() {
                child
                    .set(
                        actor,
                        "heading",
                        crate::model::next_id(&copy.id, original.get("heading")),
                    )
                    .map_err(bad)?;
            }
            let order = original.get(&format!("order:{}", source.id));
            if !order.is_empty() {
                child
                    .set(actor, &format!("order:{}", copy.id), order.to_owned())
                    .map_err(bad)?;
            }
            // Child dates are relative to the original project schedule. Each copy keeps
            // its own calendar dates, including when the template's cursor advances.
            let base = DayDate::parse_iso(source.get("anchor"))
                .or_else(|| source.start().and_then(DayDate::parse_iso));
            if let (Some(base), Some(target)) = (base, copy.start().and_then(DayDate::parse_iso)) {
                let delta = target.to_epoch_days() - base.to_epoch_days();
                for key in ["day", "due", "reminder"] {
                    let raw = original.get(key);
                    let (prefix, date) = raw
                        .strip_prefix("evening:")
                        .map_or(("", raw), |v| ("evening:", v));
                    let (date, suffix) = date.split_at(date.find('T').unwrap_or(date.len()));
                    if let Some(date) = DayDate::parse_iso(date) {
                        let next = DayDate::from_epoch_days(date.to_epoch_days() + delta);
                        child
                            .set(actor, key, format!("{prefix}{next}{suffix}"))
                            .map_err(bad)?;
                    }
                }
            }
            copy_children(c, actor, &original, &child, changed)?;
        }
        put(c, &child)?;
        changed.push(child);
    }
    Ok(())
}

fn insert(
    c: &mut dyn SqliteConnection,
    actor: &str,
    kind: Kind,
    fields: &[(String, String)],
) -> Result<Document, DbError> {
    let id = scalar(c, "SELECT lower(hex(randomblob(16)))", &[])?
        .ok_or_else(|| DbError::driver("planner.identity"))?;
    if read(c, &id)?.is_some() {
        return Err(DbError::driver("planner.collision"));
    }
    let mut d = Document::new(id, kind);
    for (k, v) in fields {
        d.set(actor, k, v.clone()).map_err(bad)?;
    }
    put(c, &d)?;
    Ok(d)
}
fn emit_regular(
    c: &mut dyn SqliteConnection,
    actor: &str,
    template: &mut Document,
    day: DayDate,
    anchor: DayDate,
    changed: &mut Vec<Document>,
) -> Result<(Document, bool), DbError> {
    let id = crate::model::next_id(&template.id, &day.to_string());
    let (copy, created) = match read(c, &id)? {
        Some(copy) => (copy, false),
        None => {
            let mut copy = template.occurrence(actor, id, day, day).map_err(bad)?;
            copy.set(actor, "repeat", String::new()).map_err(bad)?;
            copy.set(actor, "anchor", String::new()).map_err(bad)?;
            copy_children(c, actor, template, &copy, changed)?;
            put(c, &copy)?;
            (copy, true)
        }
    };
    let next = template
        .next_date(day, anchor)
        .ok_or_else(|| bad(Invalid))?;
    let advanced = template
        .occurrence(actor, template.id.clone(), day, next)
        .map_err(bad)?;
    for key in ["day", "due", "reminder"] {
        if template.get(key) != advanced.get(key) {
            template
                .set(actor, key, advanced.get(key).to_owned())
                .map_err(bad)?;
        }
    }
    Ok((copy, created))
}

fn transaction<T>(
    c: &mut dyn SqliteConnection,
    f: impl FnOnce(&mut dyn SqliteConnection) -> Result<T, DbError>,
) -> Result<T, DbError> {
    c.execute_batch("BEGIN IMMEDIATE")?;
    let result = f(c).and_then(|v| {
        c.commit()?;
        Ok(v)
    });
    if result.is_err() {
        let _ = c.rollback();
    }
    result
}
impl Database {
    pub fn open(driver: Sqlite) -> Result<Self, DbError> {
        let db = ModelContainer::open(driver, Schema::default())?;
        let actor = db.try_with_connection(|c| {
            transaction(c, |c| {
                c.execute_batch(
                    "CREATE TABLE IF NOT EXISTS planner_document(
                         id TEXT PRIMARY KEY NOT NULL, json TEXT NOT NULL);
                     CREATE TABLE IF NOT EXISTS planner_device(
                         slot INTEGER PRIMARY KEY CHECK(slot=1), actor TEXT NOT NULL);
                     INSERT OR IGNORE INTO planner_device VALUES(1,lower(hex(randomblob(16))));
                     CREATE TABLE IF NOT EXISTS planner_receipt(
                         id TEXT NOT NULL, server TEXT NOT NULL, validator TEXT NOT NULL, PRIMARY KEY(id,server));
                     CREATE TABLE IF NOT EXISTS planner_alarm(
                         slot INTEGER PRIMARY KEY, document TEXT NOT NULL UNIQUE, dismissed TEXT NOT NULL DEFAULT '');
                     CREATE TABLE IF NOT EXISTS planner_account(
                         slot INTEGER PRIMARY KEY CHECK(slot=1), url TEXT NOT NULL,
                         username TEXT NOT NULL, folder TEXT);"
                )?;
                if scalar(c, "SELECT name FROM sqlite_master WHERE type='table' AND name='planner_server'", &[])?.is_some() {
                    // A single existing destination is unambiguous. Let a user with several
                    // choose a folder before sending any further planner changes.
                    c.execute_batch(
                        "INSERT INTO planner_account(slot,url,username)
                         SELECT 1,url,username FROM planner_server WHERE (SELECT COUNT(*) FROM planner_server)=1;
                         DELETE FROM planner_receipt WHERE server NOT IN (SELECT url FROM planner_account);
                         DROP TABLE planner_server;"
                    )?;
                }
                scalar(c, "SELECT actor FROM planner_device WHERE slot=1", &[])?
                    .filter(|actor| valid_id(actor))
                    .ok_or_else(|| DbError::driver("planner.identity"))
            })
        })?;
        Ok(Self { db, actor })
    }
    pub fn load(&self) -> Result<Library, DbError> {
        self.db.try_with_connection(|c| {
            let mut rows = Vec::new();
            c.query("SELECT id,json FROM planner_document", &[], &mut |r| {
                rows.push((r.get(0), r.get(1)))
            })?;
            rows.into_iter()
                .map(|(id, json)| {
                    let key = id.as_text()?;
                    Ok((
                        key.to_owned(),
                        Document::decode(key, json.as_text()?.as_bytes()).map_err(bad)?,
                    ))
                })
                .collect()
        })
    }
    pub fn create(&self, kind: Kind, fields: &[(String, String)]) -> Result<Document, DbError> {
        self.db
            .try_with_connection(|c| transaction(c, |c| insert(c, &self.actor, kind, fields)))
    }
    pub fn capture(
        &self,
        kind: Kind,
        fields: &[(String, String)],
        steps: &str,
    ) -> Result<(Document, Vec<Document>), DbError> {
        self.db.try_with_connection(|c| {
            transaction(c, |c| {
                let root = insert(c, &self.actor, kind, fields)?;
                let created = root.get("created").parse::<u64>().unwrap_or_default();
                let mut children = Vec::new();
                for (index, title) in steps
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .enumerate()
                {
                    let step = insert(
                        c,
                        &self.actor,
                        Kind::Step,
                        &[
                            ("parent".into(), root.id.clone()),
                            ("title".into(), title.into()),
                            (
                                "created".into(),
                                created.saturating_add(index as u64).to_string(),
                            ),
                        ],
                    )?;
                    children.push(step);
                }
                Ok((root, children))
            })
        })
    }
    pub fn edit(&self, id: &str, fields: &[(String, String)]) -> Result<Document, DbError> {
        self.db.try_with_connection(|c| {
            transaction(c, |c| {
                let mut d = read(c, id)?.ok_or_else(|| DbError::driver("planner.item_missing"))?;
                for (k, v) in fields {
                    d.set(&self.actor, k, v.clone()).map_err(bad)?;
                }
                put(c, &d)?;
                Ok(d)
            })
        })
    }
    /// Complete the task, log it, and materialize its next occurrence and checklist
    /// together. Replaying a completion on another device derives the same IDs.
    pub fn complete(
        &self,
        id: &str,
        done: bool,
        date: day::datetime::DayDate,
    ) -> Result<Vec<Document>, DbError> {
        self.finish(id, if done { "1" } else { "0" }, date)
    }

    pub fn finish(&self, id: &str, status: &str, date: DayDate) -> Result<Vec<Document>, DbError> {
        let done = matches!(status, "1" | "cancelled");
        self.db.try_with_connection(|c| {
            transaction(c, |c| {
                let mut task =
                    read(c, id)?.ok_or_else(|| DbError::driver("planner.item_missing"))?;
                if !matches!(task.kind, Kind::Task | Kind::List)
                    || task.get("done") == status
                    || (task.get("done").is_empty() && status == "0")
                {
                    return Ok(vec![task]);
                }
                let mut changed = Vec::new();
                if done && task.fixed() {
                    let anchor =
                        DayDate::parse_iso(task.get("anchor")).ok_or_else(|| bad(Invalid))?;
                    let scheduled = task.start().and_then(DayDate::parse_iso).unwrap_or(anchor);
                    let (copy, _) =
                        emit_regular(c, &self.actor, &mut task, scheduled, anchor, &mut changed)?;
                    put(c, &task)?;
                    changed.push(task);
                    task = copy;
                }
                if done
                    && let Some(next) = task.successor(&self.actor, date).map_err(bad)?
                    && read(c, &next.id)?.is_none()
                {
                    copy_children(c, &self.actor, &task, &next, &mut changed)?;
                    put(c, &next)?;
                    changed.push(next);
                }
                task.set(
                    &self.actor,
                    "logged",
                    if done {
                        date.to_string()
                    } else {
                        String::new()
                    },
                )
                .map_err(bad)?;
                task.set(&self.actor, "done", status.to_owned())
                    .map_err(bad)?;
                put(c, &task)?;
                changed.push(task);
                Ok(changed)
            })
        })
    }

    /// Materialize due regular repeats even when an older copy is still open. Use the
    /// template ID and scheduled civil date as the occurrence identity on every device.
    pub fn regular(
        &self,
        id: &str,
        today: day::datetime::DayDate,
    ) -> Result<Vec<Document>, DbError> {
        self.db.try_with_connection(|c| {
            transaction(c, |c| {
                let mut template =
                    read(c, id)?.ok_or_else(|| DbError::driver("planner.item_missing"))?;
                let Some(anchor) = DayDate::parse_iso(template.get("anchor")) else {
                    return Ok(Vec::new());
                };
                let mut day = template
                    .start()
                    .and_then(DayDate::parse_iso)
                    .unwrap_or(anchor);
                let mut changed = Vec::new();
                if !template.fixed()
                    || template.flag("trash")
                    || template.flag("done")
                    || day > today
                {
                    return Ok(changed);
                }
                // A long offline interval is caught up in bounded transactions across ticks.
                for _ in 0..32 {
                    let (copy, created) =
                        emit_regular(c, &self.actor, &mut template, day, anchor, &mut changed)?;
                    if created {
                        changed.push(copy);
                    }
                    day = template
                        .start()
                        .and_then(DayDate::parse_iso)
                        .ok_or_else(|| bad(Invalid))?;
                    if day > today {
                        break;
                    }
                }
                put(c, &template)?;
                changed.push(template);
                Ok(changed)
            })
        })
    }

    pub fn reorder(&self, key: &str, ids: &[String]) -> Result<Vec<Document>, DbError> {
        self.db.try_with_connection(|c| {
            transaction(c, |c| {
                let mut changed = Vec::new();
                for (rank, id) in ids.iter().enumerate() {
                    let mut d =
                        read(c, id)?.ok_or_else(|| DbError::driver("planner.item_missing"))?;
                    let rank = rank.to_string();
                    if d.get(key) != rank {
                        d.set(&self.actor, key, rank).map_err(bad)?;
                        put(c, &d)?;
                        changed.push(d);
                    }
                }
                Ok(changed)
            })
        })
    }

    pub fn get(&self, id: &str) -> Result<Option<Document>, DbError> {
        self.db.try_with_connection(|c| read(c, id))
    }
    pub fn import(
        &self,
        remote: &Document,
        server: &str,
        validator: &str,
    ) -> Result<Document, DbError> {
        self.db.try_with_connection(|c| {
            transaction(c, |c| {
                let local = read(c, &remote.id)?;
                let joined = match &local {
                    Some(l) => l.join(remote).map_err(bad)?,
                    None => remote.clone(),
                };
                if local.as_ref() != Some(&joined) {
                    put(c, &joined)?;
                }
                if joined == *remote {
                    c.execute(
                        "INSERT OR REPLACE INTO planner_receipt VALUES(?,?,?)",
                        &[value(&joined.id), value(server), value(validator)],
                    )?;
                }
                Ok(joined)
            })
        })
    }
    pub fn account(&self) -> Result<Option<Account>, DbError> {
        self.db.try_with_connection(|c| {
            let mut row = None;
            c.query(
                "SELECT url,username,folder FROM planner_account WHERE slot=1",
                &[],
                &mut |r| {
                    row = Some((r.get(0), r.get(1), r.get(2)));
                },
            )?;
            row.map(|(url, user, folder)| {
                Ok(Account {
                    url: url.as_text()?.into(),
                    username: user.as_text()?.into(),
                    folder: match folder {
                        Value::Null => None,
                        f => Some(f.as_text()?.into()),
                    },
                })
            })
            .transpose()
        })
    }
    pub fn alarm(&self, document: &str) -> Result<(u32, String), DbError> {
        self.db.try_with_connection(|c| {
            transaction(c, |c| {
                c.execute(
                    "INSERT OR IGNORE INTO planner_alarm(document) VALUES(?)",
                    &[value(document)],
                )?;
                let mut alarm = None;
                c.query(
                    "SELECT slot,dismissed FROM planner_alarm WHERE document=?",
                    &[value(document)],
                    &mut |r| alarm = Some((r.get(0), r.get(1))),
                )?;
                let (slot, dismissed) =
                    alarm.ok_or_else(|| DbError::driver("planner.alarm_missing"))?;
                let slot = u32::try_from(slot.as_int()?)
                    .map_err(|_| DbError::driver("planner.invalid_alarm"))?;
                Ok((slot, dismissed.as_text()?.into()))
            })
        })
    }
    pub fn dismiss_alarm(&self, id: &str, occurrence: &str) -> Result<(), DbError> {
        self.db.try_with_connection(|c| {
            c.execute(
                "UPDATE planner_alarm SET dismissed=? WHERE document=?",
                &[value(occurrence), value(id)],
            )
            .map(|_| ())
        })
    }

    pub fn index(
        &self,
        server: &str,
    ) -> Result<std::collections::BTreeMap<String, Option<String>>, DbError> {
        self.db.try_with_connection(|c| {
            let mut rows = Vec::new();
            c.query(
                "SELECT d.id,r.validator FROM planner_document d
                 LEFT JOIN planner_receipt r ON r.id=d.id AND r.server=?",
                &[value(server)],
                &mut |r| rows.push((r.get(0), r.get(1))),
            )?;
            rows.into_iter()
                .map(|(id, validator)| {
                    let tag = match validator {
                        Value::Null => None,
                        value => Some(value.as_text()?.to_owned()),
                    };
                    Ok((id.as_text()?.to_owned(), tag))
                })
                .collect()
        })
    }
    pub fn set_account(&self, account: Option<&Account>) -> Result<(), DbError> {
        self.db.try_with_connection(|c| {
            transaction(c, |c| {
                c.execute("DELETE FROM planner_receipt", &[])?;
                c.execute("DELETE FROM planner_account", &[])?;
                if let Some(account) = account {
                    c.execute(
                        "INSERT INTO planner_account(slot,url,username,folder) VALUES(1,?,?,?)",
                        &[
                            value(&account.url),
                            value(&account.username),
                            account.folder.as_deref().map_or(Value::Null, value),
                        ],
                    )?;
                }
                Ok(())
            })
        })
    }
}
