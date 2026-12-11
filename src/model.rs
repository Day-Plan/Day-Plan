// Copyright © The Daybrite Project
// SPDX-License-Identifier: GPL-2.0-or-later
//! A planner object has a stable identity. Each editable field is a causal multi-value
//! register so editing a note never writes back yesterday's completion state.
use day::datetime::DayDate;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Task,
    Note,
    List,
    Group,
    Step,
    Heading,
    Calendar,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Register {
    // A live candidate for actor A has dot (A, seen[A]). Missing candidates with an
    // observed dot have been superseded. Context survives even after conflict resolution.
    seen: BTreeMap<String, u64>,
    tips: BTreeMap<String, String>,
}

impl Register {
    fn set(&mut self, actor: &str, value: String) -> Result<(), Invalid> {
        let clock = self
            .seen
            .values()
            .max()
            .copied()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or(Invalid)?;
        self.seen.insert(actor.into(), clock);
        self.tips.clear();
        self.tips.insert(actor.into(), value);
        Ok(())
    }

    fn join(&self, other: &Self) -> Result<Self, Invalid> {
        let mut joined = Self {
            seen: self.seen.clone(),
            tips: BTreeMap::new(),
        };
        for (actor, &clock) in &other.seen {
            let entry = joined.seen.entry(actor.clone()).or_default();
            *entry = (*entry).max(clock);
        }
        for (a, b) in [(self, other), (other, self)] {
            for (actor, value) in &a.tips {
                let clock = a.seen.get(actor).ok_or(Invalid)?;
                match b.seen.get(actor) {
                    Some(c) if c > clock => continue,
                    Some(c) if c == clock => match b.tips.get(actor) {
                        None => continue,
                        Some(v) if v != value => return Err(Invalid),
                        _ => {}
                    },
                    _ => {}
                }
                joined.tips.insert(actor.clone(), value.clone());
            }
        }
        if joined.tips.is_empty() {
            return Err(Invalid);
        }
        Ok(joined)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    version: u8,
    pub id: String,
    pub kind: Kind,
    fields: BTreeMap<String, Register>,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Invalid;

pub fn next_id(id: &str, child: &str) -> String {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(format!("{id}/{child}").as_bytes());
    format!(
        "{:032x}",
        u128::from_be_bytes(hash[..16].try_into().expect("SHA-256 has 32 bytes"))
    )
}

pub fn valid_id(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

pub fn tag_name(s: &str) -> String {
    s.trim().trim_start_matches('#').trim().to_lowercase()
}

impl Document {
    pub fn new(id: String, kind: Kind) -> Self {
        Self {
            version: 1,
            id,
            kind,
            fields: BTreeMap::new(),
        }
    }
    pub fn get(&self, key: &str) -> &str {
        self.fields
            .get(key)
            .and_then(|r| {
                r.tips.iter().max_by_key(|(a, v)| {
                    (
                        matches!(key, "done" | "trash")
                            && (v.as_str() == "1" || v.as_str() == "cancelled"),
                        r.seen.get(*a),
                        *a,
                    )
                })
            })
            .map_or("", |(_, v)| v.as_str())
    }
    pub fn start(&self) -> Option<&str> {
        let when = self.get("day");
        let date = when.strip_prefix("evening:").unwrap_or(when);
        DayDate::parse_iso(date).map(|_| date)
    }
    pub fn evening(&self, today: &str) -> bool {
        self.get("day").strip_prefix("evening:") == Some(today)
    }
    pub fn upcoming(&self, today: &str) -> Option<&str> {
        [self.start(), Some(self.get("due"))]
            .into_iter()
            .flatten()
            .filter(|date| *date > today)
            .min()
    }
    pub fn flag(&self, key: &str) -> bool {
        self.get(key) == "1" || (key == "done" && self.get(key) == "cancelled")
    }
    pub fn tags(&self) -> Vec<String> {
        self.fields
            .keys()
            .filter(|k| self.flag(k))
            .filter_map(|k| k.strip_prefix("tag:").map(str::to_owned))
            .collect()
    }
    pub fn alternatives(&self, key: &str) -> Vec<String> {
        self.fields
            .get(key)
            .into_iter()
            .flat_map(|r| r.tips.values().cloned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
    /// Each completed occurrence has one successor across every offline replica.
    pub fn successor(&self, actor: &str, completed: DayDate) -> Result<Option<Self>, Invalid> {
        if self.fixed() {
            return Ok(None);
        }
        let Some(next) = self.next_date(completed, completed) else {
            return Ok(None);
        };
        let copy = self.occurrence(actor, next_id(&self.id, "next"), completed, next)?;
        Ok(Some(copy))
    }

    pub fn fixed(&self) -> bool {
        !self.get("anchor").is_empty() && !self.get("repeat").is_empty()
    }

    pub fn next_date(&self, current: DayDate, anchor: DayDate) -> Option<DayDate> {
        match self.get("repeat") {
            "daily" => Some(DayDate::from_epoch_days(current.to_epoch_days() + 1)),
            "weekly" => Some(DayDate::from_epoch_days(current.to_epoch_days() + 7)),
            "monthly" | "yearly" => {
                let month = i32::from(current.month) - 1
                    + if self.get("repeat") == "monthly" {
                        1
                    } else {
                        12
                    };
                let year = current.year + month / 12;
                (1..=anchor.day)
                    .rev()
                    .find_map(|day| DayDate::new(year, (month % 12 + 1) as u8, day))
            }
            _ => None,
        }
    }

    pub fn occurrence(
        &self,
        actor: &str,
        id: String,
        base: DayDate,
        next: DayDate,
    ) -> Result<Self, Invalid> {
        let mut copy = self.copy_as(actor, id)?;
        copy.set(actor, "day", next.to_string())?;
        if let Some(deadline) = DayDate::parse_iso(self.get("due")) {
            let start = self.start().and_then(DayDate::parse_iso).unwrap_or(base);
            let offset = deadline.to_epoch_days() - start.to_epoch_days();
            copy.set(
                actor,
                "due",
                DayDate::from_epoch_days(next.to_epoch_days() + offset).to_string(),
            )?;
        }
        if let Some((day, time)) = crate::reminders::parse(self.get("reminder")) {
            let start = self.start().and_then(DayDate::parse_iso).unwrap_or(base);
            let day = DayDate::from_epoch_days(
                next.to_epoch_days() + day.to_epoch_days() - start.to_epoch_days(),
            );
            copy.set(actor, "reminder", format!("{day}T{time}"))?;
        }
        Ok(copy)
    }

    pub fn copy_as(&self, actor: &str, id: String) -> Result<Self, Invalid> {
        let mut copy = Self::new(id, self.kind);
        for key in self
            .fields
            .keys()
            .filter(|k| !matches!(k.as_str(), "done" | "logged" | "trash"))
        {
            copy.set(actor, key, self.get(key).into())?;
        }
        Ok(copy)
    }
    pub fn set(&mut self, actor: &str, key: &str, value: String) -> Result<(), Invalid> {
        if !valid_id(actor) || !self.accepts(key, &value) {
            return Err(Invalid);
        }
        let field = self.fields.entry(key.into()).or_default();
        if field.tips.len() == 1 && field.tips.values().next() == Some(&value) {
            return Ok(());
        }
        field.set(actor, value)
    }
    fn accepts(&self, key: &str, v: &str) -> bool {
        let item = matches!(self.kind, Kind::Task | Kind::Note);
        match key {
            "created" => v.parse::<u64>().is_ok_and(|n| n.to_string() == v),
            "title" => v.len() <= 4096,
            "body" => (item || self.kind == Kind::List) && v.len() <= 256 * 1024,
            "trash" => matches!(v, "0" | "1"),
            "star" => item && matches!(v, "0" | "1"),
            "done" => {
                matches!(self.kind, Kind::Task | Kind::Step | Kind::List)
                    && matches!(v, "0" | "1" | "cancelled")
            }
            "parent" => self.kind != Kind::Group && (v.is_empty() || valid_id(v) && v != self.id),
            "color" => matches!(v, "iris" | "mint" | "rose" | "amber" | "blue" | "slate"),
            "due" | "logged" => {
                (item || self.kind == Kind::List)
                    && (v.is_empty() || DayDate::parse_iso(v).is_some())
            }
            "day" => {
                (item || self.kind == Kind::List)
                    && (matches!(v, "" | "anytime" | "someday")
                        || DayDate::parse_iso(v.strip_prefix("evening:").unwrap_or(v)).is_some())
            }
            "reminder" => {
                self.kind == Kind::Task && (v.is_empty() || crate::reminders::parse(v).is_some())
            }
            "ical" => self.kind == Kind::Calendar && v.len() <= crate::calendar::MAX_CALENDAR,
            "anchor" => {
                matches!(self.kind, Kind::Task | Kind::List)
                    && (v.is_empty() || DayDate::parse_iso(v).is_some())
            }
            "heading" => item && (v.is_empty() || valid_id(v)),
            "repeat" => {
                matches!(self.kind, Kind::Task | Kind::List)
                    && matches!(v, "" | "daily" | "weekly" | "monthly" | "yearly")
            }
            order
                if order.strip_prefix("order:").is_some_and(|scope| {
                    valid_id(scope)
                        || matches!(
                            scope,
                            "today" | "inbox" | "anytime" | "someday" | "upcoming"
                        )
                }) =>
            {
                v.parse::<i64>().is_ok_and(|n| n.to_string() == v)
            }
            tag if tag.starts_with("tag:") => {
                let name = &tag[4..];
                (item || matches!(self.kind, Kind::List | Kind::Group))
                    && !name.is_empty()
                    && name.len() <= 80
                    && tag_name(name) == name
                    && !name.chars().any(|c| c.is_control() || c == ',')
                    && matches!(v, "0" | "1")
            }
            _ => false,
        }
    }
    fn validate(&self, expected: &str) -> Result<(), Invalid> {
        if self.version != 1
            || self.id != expected
            || !valid_id(expected)
            || !self.fields.contains_key("title")
            || self.fields.len() > 1024
        {
            return Err(Invalid);
        }
        for (key, r) in &self.fields {
            if r.tips.is_empty()
                || r.seen.len() > 1024
                || r.seen
                    .iter()
                    .any(|(a, &c)| !valid_id(a) || c == 0 || c >= i64::MAX as u64)
                || r.tips
                    .iter()
                    .any(|(a, v)| !r.seen.contains_key(a) || !self.accepts(key, v))
            {
                return Err(Invalid);
            }
        }
        Ok(())
    }
    pub fn encode(&self) -> Result<Vec<u8>, Invalid> {
        self.validate(&self.id)?;
        let bytes = serde_json::to_vec(self).map_err(|_| Invalid)?;
        if bytes.len() > MAX_BYTES {
            return Err(Invalid);
        }
        Ok(bytes)
    }
    pub fn decode(expected: &str, bytes: &[u8]) -> Result<Self, Invalid> {
        if bytes.len() > MAX_BYTES {
            return Err(Invalid);
        }
        let d: Self = serde_json::from_slice(bytes).map_err(|_| Invalid)?;
        d.validate(expected)?;
        Ok(d)
    }
    pub fn join(&self, other: &Self) -> Result<Self, Invalid> {
        if self.id != other.id || self.kind != other.kind || self.version != other.version {
            return Err(Invalid);
        }
        let mut joined = self.clone();
        for (key, r) in &other.fields {
            let field = match joined.fields.get(key) {
                Some(local) => local.join(r)?,
                None => r.clone(),
            };
            joined.fields.insert(key.clone(), field);
        }
        joined.validate(&self.id)?;
        Ok(joined)
    }
}

pub type Library = BTreeMap<String, Document>;

/// A project and its enclosing area supply tags to their tasks without duplicating them.
pub fn tagged(d: &Document, key: &str, library: &Library) -> bool {
    if d.flag(key) {
        return true;
    }
    let Some(parent) = library
        .get(d.get("parent"))
        .filter(|p| !p.flag("trash") && matches!(p.kind, Kind::List | Kind::Group))
    else {
        return false;
    };
    parent.flag(key)
        || (parent.kind == Kind::List
            && library
                .get(parent.get("parent"))
                .is_some_and(|a| a.kind == Kind::Group && !a.flag("trash") && a.flag(key)))
}

pub fn in_scope(d: &Document, scope: &str, library: &Library, today: &str) -> bool {
    if scope == "find" && matches!(d.kind, Kind::List | Kind::Group) {
        return !d.flag("trash");
    }
    if d.kind == Kind::List {
        if d.flag("trash") {
            return scope == "trash";
        }
        if d.flag("done") {
            return scope == "logbook";
        }
        return match scope {
            "today" => {
                d.start().is_some_and(|s| s <= today)
                    || (!d.get("due").is_empty() && d.get("due") <= today)
            }
            "upcoming" => d.upcoming(today).is_some(),
            "someday" => d.get("day") == "someday",
            tag if tag.starts_with("tag:") => tagged(d, tag, library),
            _ => false,
        };
    }
    if !matches!(d.kind, Kind::Task | Kind::Note) {
        return false;
    }
    if scope == "trash" {
        return d.flag("trash");
    }
    if d.flag("trash") {
        return false;
    }
    if scope == "logbook" {
        return d.flag("done");
    }
    if scope == "find" {
        return true;
    }
    if d.flag("done") {
        return false;
    }
    let parent = library
        .get(d.get("parent"))
        .filter(|p| matches!(p.kind, Kind::List | Kind::Group) && !p.flag("trash"));
    if parent.is_some_and(|p| p.kind == Kind::List && p.flag("done"))
        && !parent.is_some_and(|p| p.id == scope)
    {
        return false;
    }
    let inbox = parent.is_none() && d.get("day").is_empty();
    let due = d.get("due");
    let urgent = !due.is_empty() && due <= today;
    match scope {
        "inbox" => inbox,
        "today" => urgent || d.start().is_some_and(|date| date <= today),
        "upcoming" => d.upcoming(today).is_some(),
        "someday" => d.get("day") == "someday",
        "anytime" => {
            urgent
                || (!inbox
                    && d.get("day") != "someday"
                    && d.start().is_none_or(|date| date <= today))
        }
        tag if tag.starts_with("tag:") => tagged(d, tag, library),
        id => parent.is_some_and(|p| p.id == id || p.kind == Kind::List && p.get("parent") == id),
    }
}
