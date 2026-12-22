// Copyright © The Daybrite Project
// SPDX-License-Identifier: GPL-2.0-or-later
use crate::{
    model::Kind,
    res,
    scene::{Scene, name},
};
use calcard::{
    Entry, Parser,
    common::timezone::Tz,
    icalendar::{ICalendarComponentType, ICalendarProperty, ICalendarStatus},
};
use day::{datetime::DayDate, prelude::*};

pub const MAX_CALENDAR: usize = 512 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Event {
    pub start: i64,
    end: i64,
    all_day: bool,
    title: String,
}

impl Event {
    pub fn time(&self) -> String {
        if self.all_day {
            res::str::all_day().format()
        } else {
            day::format_date(self.start as f64, day::DateFields::HourMinute)
        }
    }
    pub fn name(&self) -> String {
        if self.title.is_empty() {
            res::str::calendar_event().format()
        } else {
            self.title.clone()
        }
    }
}
// These values are local civil seconds solely for grouping and formatting dates.
// A floating iCalendar time already carries the intended local wall clock.
fn local_seconds(epoch: i64, floating: bool) -> i64 {
    if floating {
        return epoch;
    }
    #[cfg(not(target_arch = "wasm32"))]
    let offset = chrono::DateTime::from_timestamp(epoch, 0)
        .map(|date| {
            date.with_timezone(&chrono::Local)
                .offset()
                .local_minus_utc()
        })
        .unwrap_or_default();
    #[cfg(target_arch = "wasm32")]
    let offset = {
        #[link(wasm_import_module = "env")]
        unsafe extern "C" {
            fn day_datetime_local_offset_secs(epoch: f64) -> i32;
        }
        // SAFETY: Day's web host provides the same scalar clock import used by DayDate.
        unsafe { day_datetime_local_offset_secs(epoch as f64) }
    };
    epoch + i64::from(offset)
}

fn events(data: &str) -> Result<Vec<Event>, ()> {
    if data.len() > MAX_CALENDAR {
        return Err(());
    }
    let mut parser = Parser::new(data);
    let mut out = Vec::new();
    let mut found = false;
    loop {
        let calendar = match parser.entry() {
            Entry::ICalendar(c) => c,
            Entry::Eof => break,
            _ => return Err(()),
        };
        found = true;
        let expanded = calendar.expand_dates(Tz::Floating, 8192);
        if expanded.errors.iter().any(|err| {
            calendar.components[err.comp_id as usize].component_type
                == ICalendarComponentType::VEvent
        }) {
            return Err(());
        }
        for e in expanded.events {
            let comp = &calendar.components[e.comp_id as usize];
            if comp.component_type != ICalendarComponentType::VEvent
                || comp.status() == Some(&ICalendarStatus::Cancelled)
            {
                continue;
            }
            let dt = comp
                .property(&ICalendarProperty::Dtstart)
                .and_then(|p| p.values.first())
                .and_then(|v| v.as_partial_date_time());
            let all_day = dt.is_some_and(|dt| !dt.has_time());
            let title = comp
                .property(&ICalendarProperty::Summary)
                .and_then(|p| p.values.first())
                .and_then(|v| v.as_text())
                .unwrap_or_default()
                .to_owned();
            let Some(event) = e.try_into_date_time() else {
                return Err(());
            };
            let start = local_seconds(
                event.start.timestamp(),
                all_day || event.start.timezone() == Tz::Floating,
            );
            let end = local_seconds(
                event.end.timestamp(),
                all_day || event.end.timezone() == Tz::Floating,
            );
            out.push(Event {
                start,
                end,
                all_day,
                title,
            });
        }
    }
    if !found {
        return Err(());
    }
    out.sort();
    Ok(out)
}

fn import(sc: Scene, id: Option<String>, title: String, data: String) -> bool {
    if events(&data).is_err() {
        sc.message.set(res::str::calendar_invalid().format());
        return false;
    }
    sc.save_calendar(id, title, data);
    sc.message.get_untracked().is_empty()
}
fn choose(sc: Scene, id: Option<String>) {
    sc.owner.enter(|| {
        day::task(async move {
            let Some(file) = open_file()
                .filter(res::str::calendar_files().format(), &["ics", "ical"])
                .await
            else {
                return;
            };
            let title = file
                .file_name()
                .unwrap_or_else(|| res::str::calendars().format());
            match file
                .read_limited(MAX_CALENDAR)
                .await
                .ok()
                .and_then(|bytes| String::from_utf8(bytes).ok())
            {
                Some(data) => {
                    import(sc, id, title, data);
                }
                None => sc.message.set(res::str::calendar_invalid().format()),
            }
        })
    });
}
pub fn page(sc: Scene) -> impl Piece {
    let source = Signal::new(String::new());
    let title = Signal::new(String::new());
    scroll(
        form((
            section((
                label(res::str::calendar_help()).secondary(),
                button(res::str::calendar_file()).action(move || choose(sc, None)),
                text_field(title)
                    .placeholder(res::str::calendar_name())
                    .a11y(|a| a.label(res::str::calendar_name()))
                    .id(day::id!(calendar_name)),
                text_area(source)
                    .min_lines(2)
                    .placeholder(res::str::calendar_data())
                    .a11y(|a| a.label(res::str::calendar_data()))
                    .id(day::id!(calendar_data)),
                button(res::str::calendar_import())
                    .id(day::id!(calendar_import))
                    .action(move || {
                        if import(sc, None, title.get_untracked(), source.get_untracked()) {
                            source.set(String::new());
                            title.set(String::new());
                        }
                    }),
            ))
            .title(res::str::calendars()),
            each(
                items(
                    move || {
                        sc.library.with(|l| {
                            l.values()
                                .filter(|d| d.kind == Kind::Calendar && !d.flag("trash"))
                                .map(|d| (d.id.clone(), name(d)))
                                .collect::<Vec<_>>()
                        })
                    },
                    |c: &(String, String)| c.0.clone(),
                ),
                move |slot| {
                    section((
                        label(move || slot.get().1)
                            .font(Font::Headline)
                            .a11y(|a| a.role(Role::Heading(2))),
                        button(res::str::calendar_replace())
                            .action(move || choose(sc, Some(slot.get().0))),
                        button(res::str::move_trash())
                            .action(move || sc.edit(&slot.get().0, "trash", "1".into())),
                    ))
                },
            ),
        ))
        .padding(Space::M),
    )
}

pub fn visible_events(sc: Scene) -> day::reactive::Memo<Vec<Event>> {
    let sources = day::reactive::Memo::new(move || {
        sc.library.with(|l| {
            l.values()
                .filter(|d| d.kind == Kind::Calendar && !d.flag("trash"))
                .map(|d| d.get("ical").to_owned())
                .collect::<Vec<_>>()
        })
    });
    let entries = day::reactive::Memo::new(move || {
        let mut result = sources.with(|data| {
            data.iter()
                .filter_map(|source| events(source).ok())
                .flatten()
                .collect::<Vec<_>>()
        });
        result.sort();
        result
    });
    day::reactive::Memo::new(move || {
        let today = DayDate::parse_iso(&sc.today.get())
            .unwrap_or_else(DayDate::today_local)
            .to_epoch_days()
            * 86400;
        let (start, end) = match sc.list_scope().as_str() {
            "today" => (today, today + 86400),
            "upcoming" => (today + 86400, today + 8 * 86400),
            _ => return Vec::new(),
        };
        entries.with(|e| {
            e.iter()
                .filter(|e| e.start < end && e.end.max(e.start + 1) > start)
                .cloned()
                .collect::<Vec<_>>()
        })
    })
}

pub fn agenda(sc: Scene, visible: day::reactive::Memo<Vec<Event>>) -> impl Piece {
    when(
        move || sc.scope.get().as_deref() == Some("today") && !visible.with(Vec::is_empty),
        move || {
            scroll(
                column((each(
                    items(
                        move || visible.with(|v| v.iter().cloned().enumerate().collect::<Vec<_>>()),
                        |r: &(usize, Event)| r.0,
                    ),
                    move |slot| {
                        row((
                            label(move || slot.field(|(_, e)| e.time()))
                                .font(Font::Footnote)
                                .color(Color::hex(0x467BA2)),
                            label(move || slot.field(|(_, e)| e.name()))
                                .font(Font::Footnote)
                                .grow(Dimension::Width),
                        ))
                        .spacing(Space::S)
                    },
                ),))
                .align(HAlign::Leading)
                .padding(Space::S),
            )
            .height(move || visible.with(|v| 22.0 + 18.0 * v.len().min(7) as f64))
            .background(Ink::adaptive(Color::hex(0xF3F5F7), Color::hex(0x292C30)))
            .corner_radius(9.0)
            .padding(Space::S)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn floating_recurrence_and_exclusion_preserve_wall_clock() {
        // Synthetic calendar text, including an escaped comma and a folded summary.
        let fixture = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:fixture\r\nDTSTART:20260501T090000\r\nRRULE:FREQ=DAILY;COUNT=3\r\nEXDATE:20260502T090000\r\nSUMMARY:Field\\,\r\n  notes\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let occurrences = events(fixture).unwrap();
        assert_eq!(occurrences.len(), 2);
        assert_eq!(occurrences[0].title, "Field, notes");
        assert_eq!(occurrences[1].start - occurrences[0].start, 2 * 86400);
        assert_eq!(occurrences[0].start.rem_euclid(86400), 9 * 3600);
        assert!(!occurrences[0].all_day);
        assert!(events("not a calendar").is_err());
    }
}
