// Copyright © The Daybrite Project
// SPDX-License-Identifier: GPL-2.0-or-later
use crate::{
    model::{Document, Kind},
    res,
    scene::{Field, Scene, name},
};
use day::{
    datetime::{DayDate, DayTime},
    prelude::*,
};
use day_part_local_notify::{Channel, Importance, NotifId, Notification, Trigger};
use day_part_permissions::{Permission, request_future};
use std::time::Duration;

pub fn parse(value: &str) -> Option<(DayDate, DayTime)> {
    let (date, time) = value.split_once('T')?;
    Some((DayDate::parse_iso(date)?, DayTime::parse_iso(time)?))
}

// The wire format describes local civil time. Resolve it on each device, with
// the offset at the reminder's date (which may differ from today's offset).
fn epoch(date: DayDate, time: DayTime) -> Option<i64> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use chrono::{Local, NaiveDate, TimeZone};
        let civil = NaiveDate::from_ymd_opt(date.year, date.month.into(), date.day.into())?
            .and_hms_opt(time.hour.into(), time.minute.into(), time.second.into())?;
        // In a DST gap use the first valid minute. In a fold use the earlier instant.
        (0..=180)
            .find_map(|minutes| {
                Local
                    .from_local_datetime(&(civil + chrono::Duration::minutes(minutes)))
                    .earliest()
            })
            .map(|t| t.timestamp())
    }
    #[cfg(target_arch = "wasm32")]
    {
        #[link(wasm_import_module = "env")]
        unsafe extern "C" {
            fn day_plan_local_epoch(y: i32, m: u32, d: u32, h: u32, min: u32) -> f64;
        }
        // SAFETY: the bundled storage module provides this scalar-only browser clock import.
        let secs = unsafe {
            day_plan_local_epoch(
                date.year,
                date.month.into(),
                date.day.into(),
                time.hour.into(),
                time.minute.into(),
            )
        };
        secs.is_finite().then_some(secs as i64)
    }
}

#[derive(Clone, PartialEq)]
struct Alarm {
    id: String,
    when: String,
    title: String,
}
impl Alarm {
    fn from(d: &Document) -> Option<Self> {
        (d.kind == Kind::Task
            && !d.flag("done")
            && !d.flag("trash")
            && !d.get("reminder").is_empty())
        .then(|| Self {
            id: d.id.clone(),
            when: d.get("reminder").into(),
            title: name(d),
        })
    }
}

pub fn install(sc: Scene) {
    let refresh = Signal::new(0u32);
    let pending = Signal::new(Vec::<(i64, String, String)>::new());
    watch(
        move || {
            (
                refresh.get(),
                sc.library
                    .with(|l| l.values().filter_map(Alarm::from).collect::<Vec<_>>()),
            )
        },
        move |(_, alarms), previous| {
            let db = sc.db.get_untracked();
            if let Some((_, old)) = previous {
                for a in old.iter().filter(|a| !alarms.iter().any(|b| b.id == a.id)) {
                    if let Ok((id, _)) = db.alarm(&a.id) {
                        day_part_local_notify::cancel(NotifId(id));
                    }
                }
            }
            let mut next = Vec::new();
            for alarm in alarms {
                let Some(at) = parse(&alarm.when).and_then(|(d, t)| epoch(d, t)) else {
                    continue;
                };
                let Ok((id, dismissed)) = db.alarm(&alarm.id) else {
                    sc.message.set(res::str::storage_failed().format());
                    continue;
                };
                if dismissed == alarm.when {
                    continue;
                }
                next.push((at, alarm.id.clone(), alarm.when.clone()));
                if previous.is_some_and(|(revision, old)| {
                    *revision == refresh.get_untracked() && old.contains(alarm)
                }) {
                    continue;
                }
                let delay = at - day::datetime::now_epoch_secs();
                let id = NotifId(id);
                day_part_local_notify::cancel(id);
                if delay > 0 && day_part_local_notify::capabilities().post {
                    Channel::new("planner-reminders", Importance::Default)
                        .name(res::str::reminder().format())
                        .register();
                    let _ = Notification::new(alarm.title.clone())
                        .id(id)
                        .channel("planner-reminders")
                        .trigger(Trigger::In(Duration::from_secs(delay as u64)))
                        .post();
                }
            }
            next.sort();
            pending.set(next);
            sc.due_reminder.set(None);
        },
    );
    sc.owner.enter(|| {
        day::task(async move {
            // Re-arm after a permission change, travel, or the device's UTC offset changes.
            let mut last_offset = None;
            loop {
                let local_day = DayDate::today_local();
                let local_time = DayTime::now_local();
                let offset_minutes = (local_day.to_epoch_days() * 86400
                    + local_time.seconds_of_day()
                    - day::datetime::now_epoch_secs()
                    + 30)
                    .div_euclid(60);
                let permission = day_part_permissions::status(Permission::Notifications);
                let state = (offset_minutes, permission);
                if last_offset
                    .replace(state)
                    .is_some_and(|before| before != state)
                {
                    refresh.update(|v| *v = v.wrapping_add(1));
                }
                if sc.due_reminder.get_untracked().is_none() {
                    let due = pending.with_untracked(|v| {
                        v.first()
                            .filter(|(t, _, _)| *t <= day::datetime::now_epoch_secs())
                            .cloned()
                    });
                    if let Some((_, id, when)) = due {
                        pending.update(|v| {
                            v.remove(0);
                        });
                        sc.due_reminder.set(Some((id, when)));
                    }
                }
                day::sleep(5000).await;
            }
        })
    });
}

#[derive(Clone)]
struct Enabled {
    field: Field<String>,
    sc: Scene,
    id: String,
}
impl Binding<bool> for Enabled {
    fn read(&self) -> bool {
        !self.field.read().is_empty()
    }
    fn peek(&self) -> bool {
        !self.field.peek().is_empty()
    }
    fn write(&self, v: bool) {
        if !v {
            self.field.write(String::new());
            return;
        }
        let now = DayTime::now_local().seconds_of_day() + 3600;
        let today = DayDate::today_local();
        let default_date =
            DayDate::from_epoch_days(today.to_epoch_days() + now.div_euclid(86400)).to_string();
        let date = self.sc.library.with_untracked(|l| {
            l.get(&self.id)
                .and_then(Document::start)
                .filter(|s| *s >= default_date.as_str())
                .unwrap_or(&default_date)
                .to_owned()
        });
        let when = format!("{date}T{}", DayTime::from_seconds_of_day(now / 60 * 60));
        let field = self.field.clone();
        let sc = self.sc;
        sc.owner.enter(|| {
            day::task(async move {
                if !request_future(Permission::Notifications).await.is_granted() {
                    sc.message.set(res::str::in_app_reminders().format());
                }
                field.write(when);
            })
        });
    }
    fn write_teardown(&self, _: bool) {}
}
#[derive(Clone)]
struct Civil(Field<String>);
impl Binding<DayDate> for Civil {
    fn read(&self) -> DayDate {
        parse(&self.0.read()).map_or_else(DayDate::today_local, |v| v.0)
    }
    fn peek(&self) -> DayDate {
        parse(&self.0.peek()).map_or_else(DayDate::today_local, |v| v.0)
    }
    fn write(&self, date: DayDate) {
        if let Some((_, time)) = parse(&self.0.peek()) {
            self.0.write(format!("{date}T{time}"));
        }
    }
    fn write_teardown(&self, _: DayDate) {}
}
impl Binding<DayTime> for Civil {
    fn read(&self) -> DayTime {
        parse(&self.0.read()).map_or_else(DayTime::now_local, |v| v.1)
    }
    fn peek(&self) -> DayTime {
        parse(&self.0.peek()).map_or_else(DayTime::now_local, |v| v.1)
    }
    fn write(&self, time: DayTime) {
        if let Some((date, _)) = parse(&self.0.peek()) {
            self.0.write(format!("{date}T{time}"));
        }
    }
    fn write_teardown(&self, _: DayTime) {}
}
pub fn controls(sc: Scene, id: &str) -> impl Piece + use<> {
    let field = sc.field(id, "reminder");
    let civil = Civil(field.clone());
    section((
        labeled(
            res::str::reminder(),
            toggle(Enabled {
                field: field.clone(),
                sc,
                id: id.into(),
            })
            .id(day::id!(set_reminder)),
        ),
        when(
            move || !field.read().is_empty(),
            move || {
                column((
                    labeled(
                        res::str::reminder_date(),
                        date_picker(civil.clone()).id(day::id!(reminder_date)),
                    ),
                    labeled(
                        res::str::reminder_time(),
                        time_picker(civil.clone()).id(day::id!(reminder_time)),
                    ),
                ))
            },
        ),
    ))
}
pub fn banner(sc: Scene) -> impl Piece {
    // The banner appears at the foot of the window, away from the focus: read it out.
    watch(
        move || sc.due_reminder.get(),
        move |due, _| {
            if let Some((id, _)) = due
                && let Some(title) = sc.library.with_untracked(|l| l.get(id).map(name))
            {
                announce(&res::str::reminder_due(title).format());
            }
        },
    );
    when(
        move || sc.due_reminder.get().is_some(),
        move || {
            row((
                label(move || {
                    sc.due_reminder
                        .get()
                        .and_then(|(id, _)| sc.library.with(|l| l.get(&id).map(name)))
                        .map(|title| res::str::reminder_due(title).format())
                        .unwrap_or_default()
                })
                .grow(Dimension::Width),
                button(res::str::dismiss()).action(move || {
                    if let Some((id, when)) = sc.due_reminder.get_untracked() {
                        if sc.db.get_untracked().dismiss_alarm(&id, &when).is_ok() {
                            sc.due_reminder.set(None);
                        } else {
                            sc.message.set(res::str::storage_failed().format());
                        }
                    }
                }),
            ))
            .padding(Space::M)
        },
    )
}
