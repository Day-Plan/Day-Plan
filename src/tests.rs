// Copyright © The Daybrite Project
// SPDX-License-Identifier: GPL-2.0-or-later
//! All titles, bodies, actor IDs and accounts in this module are synthetic fixtures.
use crate::{
    database::{Account, Database},
    model::{Document, Kind, Library, in_scope},
    sync::{Failure, exchange},
};
use day_persistence::Sqlite;
use day_sync::{Store, documents::DocumentStore};
use day_sync_webdav::{
    WebDavStore,
    webdav::{Client, Condition, Endpoint, ResourcePath},
};
use futures_lite::future::block_on;

const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const C: &str = "cccccccccccccccccccccccccccccccc";
const ID: &str = "0123456789abcdef0123456789abcdef";
fn task() -> Document {
    let mut d = Document::new(ID.into(), Kind::Task);
    d.set(A, "title", "Fixture".into())
        .expect("valid synthetic title");
    d
}
fn field(k: &str, v: &str) -> (String, String) {
    (k.into(), v.into())
}
fn database() -> Database {
    Database::open(Sqlite::memory()).expect("open a synthetic in-memory planner")
}

#[test]
fn inline_search_finds_checklist_text_outside_the_current_list_then_restores_its_filter() {
    let db = database();
    let inbox = db
        .create(
            Kind::Task,
            &[field("title", "Read minutes"), field("tag:desk", "1")],
        )
        .expect("create inbox fixture");
    let (other, _) = db
        .capture(
            Kind::Task,
            &[field("title", "Make repairs"), field("day", "someday")],
            "Replace gasket",
        )
        .expect("create someday fixture");
    let scene = crate::scene::Scene::open(db).expect("open search fixture");
    scene.tag_filter.set("tag:desk".into());
    scene.query.set("  GASKET  ".into());
    assert_eq!(scene.visible(), vec![other]);
    assert_eq!(scene.scope.get().as_deref(), Some("inbox"));
    scene.query.set(String::new());
    assert_eq!(scene.visible(), vec![inbox]);
    assert_eq!(scene.tag_filter.get(), "tag:desk");
}

#[test]
fn concurrent_fields_reopen_and_late_replays() {
    let base = task();
    let mut a = base.clone();
    let mut b = base.clone();
    a.set(A, "done", "1".into()).unwrap();
    b.set(B, "body", "Edited offline".into()).unwrap();
    let mut merged = a.join(&b).unwrap();
    assert_eq!(merged, b.join(&a).unwrap());
    assert!(merged.flag("done"));
    assert_eq!(merged.get("body"), "Edited offline");
    merged.set(B, "done", "0".into()).unwrap();
    for stale in [&base, &a, &b, &merged.clone()] {
        assert_eq!(merged.join(stale).unwrap(), merged);
    }
    assert!(!merged.flag("done"));
}
#[test]
fn simultaneous_completion_and_reopen_have_a_consistent_winner() {
    let mut a = task();
    a.set(A, "done", "1".into()).unwrap();
    let mut b = a.clone();
    a.set(A, "done", "0".into()).unwrap();
    b.set(B, "done", "0".into()).unwrap();
    b.set(B, "done", "1".into()).unwrap();
    let merged = a.join(&b).unwrap();
    assert_eq!(merged, b.join(&a).unwrap());
    assert!(merged.flag("done"));
    let mut reopen = merged.clone();
    reopen.set(A, "done", "0".into()).unwrap();
    assert!(!reopen.join(&b).unwrap().flag("done"));
}
#[test]
fn concurrent_text_is_recoverable_and_choice_survives_a_stale_replica() {
    let mut a = task();
    let mut b = a.clone();
    a.set(A, "body", "First draft".into()).unwrap();
    b.set(B, "body", "Second draft".into()).unwrap();
    let mut joined = a.join(&b).unwrap();
    assert_eq!(joined.alternatives("body"), ["First draft", "Second draft"]);
    joined.set(C, "body", "First draft".into()).unwrap();
    assert_eq!(
        joined.join(&b).unwrap().alternatives("body"),
        ["First draft"]
    );
}
#[test]
fn removal_and_restore_are_independent_of_stale_text_and_list_membership() {
    let mut a = task();
    a.set(A, "parent", B.into()).unwrap();
    let mut b = a.clone();
    a.set(A, "trash", "1".into()).unwrap();
    b.set(B, "title", "Revised".into()).unwrap();
    let mut joined = a.join(&b).unwrap();
    assert!(joined.flag("trash"));
    assert_eq!(joined.get("title"), "Revised");
    assert!(in_scope(&joined, "trash", &Library::new(), "2026-05-03"));
    joined.set(C, "trash", "0".into()).unwrap();
    assert!(!joined.join(&a).unwrap().flag("trash"));
    assert!(in_scope(&joined, "inbox", &Library::new(), "2026-05-03")); // parent unavailable
    let mut list = Document::new(B.into(), Kind::List);
    list.set(B, "title", "Field notes".into()).unwrap();
    let library = Library::from([(B.into(), list)]);
    assert!(!in_scope(&joined, "inbox", &library, "2026-05-03"));
}
#[test]
fn merge_laws_hold_under_interleaved_edits_and_duplicate_delivery() {
    let actors = [A, B, C];
    let mut replicas = [task(), task(), task()];
    let mut rng = 127u32;
    for i in 0..1200 {
        rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
        let n = (rng % 3) as usize;
        let other = (n + 1 + (rng as usize / 17) % 2) % 3;
        match rng % 8 {
            0 | 1 => replicas[n] = replicas[n].join(&replicas[other]).unwrap(),
            2 => replicas[n]
                .set(actors[n], "body", format!("Fixture {i}"))
                .unwrap(),
            3 => replicas[n]
                .set(actors[n], "tag:field", ((rng >> 8) % 2).to_string())
                .unwrap(),
            4 => replicas[n]
                .set(actors[n], "trash", ((rng >> 9) % 2).to_string())
                .unwrap(),
            _ => replicas[n]
                .set(actors[n], "done", ((rng >> 10) % 2).to_string())
                .unwrap(),
        }
        let [a, b, c] = &replicas;
        let merged = a.join(b).unwrap().join(c).unwrap();
        assert_eq!(merged, c.join(&b.join(a).unwrap()).unwrap());
        assert_eq!(merged, merged.join(b).unwrap());
        assert_eq!(
            merged,
            Document::decode(ID, &merged.encode().unwrap()).unwrap()
        );
    }
}
#[test]
fn rejects_invalid_dates_sizes_ids_types_revisions_and_actor_forks() {
    let mut d = task();
    for (k, v) in [
        ("due", "2025-02-29"),
        ("due", "2024-2-29"),
        ("done", "true"),
        ("tag:", "1"),
        ("parent", ID),
        ("tag:Bad", "1"),
        ("unknown", "x"),
    ] {
        assert!(d.set(A, k, v.into()).is_err());
    }
    assert!(d.set(A, "due", "2024-02-29".into()).is_ok());
    assert!(d.set(A, "body", "x".repeat(256 * 1024 + 1)).is_err());
    assert!(Document::decode(B, &d.encode().unwrap()).is_err());
    let mut json: serde_json::Value = serde_json::from_slice(&d.encode().unwrap()).unwrap();
    json["version"] = 2.into();
    assert!(Document::decode(ID, &serde_json::to_vec(&json).unwrap()).is_err());
    let mut other = d.clone();
    d.set(A, "body", "one".into()).unwrap();
    other.set(A, "body", "two".into()).unwrap();
    assert!(d.join(&other).is_err());
    assert!(
        Document::new(ID.into(), Kind::Note)
            .set(A, "done", "1".into())
            .is_err()
    );
}
#[test]
fn smart_views_use_civil_dates_and_completed_items_leave_focus() {
    let mut d = task();
    d.set(A, "due", "2026-05-01".into()).unwrap();
    assert!(in_scope(&d, "today", &Library::new(), "2026-05-02"));
    assert!(!in_scope(&d, "today", &Library::new(), "2026-04-30"));
    d.set(A, "day", "2026-04-30".into()).unwrap();
    assert!(in_scope(&d, "today", &Library::new(), "2026-04-30"));
    d.set(A, "done", "1".into()).unwrap();
    assert!(!in_scope(&d, "today", &Library::new(), "2026-05-02"));
    assert!(in_scope(&d, "logbook", &Library::new(), "2026-05-02"));
}
#[test]
fn sqlite_reopens_and_partial_edits_roll_back() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("fixture.sqlite");
    let d = {
        let db = Database::open(Sqlite::at(&path)).unwrap();
        let d = db
            .create(Kind::Task, &[field("title", "A"), field("tag:école", "1")])
            .unwrap();
        assert!(
            db.edit(
                &d.id,
                &[field("title", "Must roll back"), field("done", "invalid")]
            )
            .is_err()
        );
        d
    };
    let db = Database::open(Sqlite::at(&path)).unwrap();
    assert_eq!(db.get(&d.id).unwrap().unwrap(), d);
    let before = db.load().unwrap();
    assert!(
        db.create(Kind::Note, &[field("body", "No title field")])
            .is_err()
    );
    assert_eq!(before, db.load().unwrap());
}
fn dav() -> (day_webdav::testing::Server, WebDavStore) {
    let s = day_webdav::testing::Server::start().expect("bind synthetic loopback DAV fixture");
    let client =
        Client::builder(Endpoint::loopback(&s.url()).expect("numeric loopback fixture URL"))
            .build();
    (s, WebDavStore::new(client))
}
#[test]
fn three_replicas_share_one_folder_and_repair_missing_remote_files() {
    let (_s1, one) = dav();
    block_on(async {
        one.client().check_document_collection().await.unwrap();
        let a = database();
        let b = database();
        let third = database();
        let task = a
            .create(Kind::Task, &[field("title", "Bring pencils")])
            .unwrap();
        let step = a
            .create(
                Kind::Step,
                &[field("title", "Sharpen"), field("parent", &task.id)],
            )
            .unwrap();
        exchange(&a, &one, |_| {}).await.unwrap();
        exchange(&third, &one, |_| {}).await.unwrap();
        exchange(&b, &one, |_| {}).await.unwrap();
        a.edit(&task.id, &[field("done", "1"), field("tag:coast", "1")])
            .unwrap();
        b.edit(
            &task.id,
            &[field("body", "Offline on B"), field("trash", "1")],
        )
        .unwrap();
        b.edit(&step.id, &[field("done", "1")]).unwrap();
        for db in [&a, &b, &third, &a] {
            exchange(db, &one, |_| {}).await.unwrap();
        }
        let expected = a.load().unwrap();
        assert_eq!(expected, b.load().unwrap());
        assert_eq!(expected, third.load().unwrap());
        assert!(expected[&task.id].flag("done"));
        assert!(expected[&task.id].flag("trash"));
        assert_eq!(expected[&task.id].tags(), ["coast"]);
        let dir = ["day-plan-v2".into()];
        let filename = format!("{}.pack", &task.id[..1]);
        one.delete(&dir, &filename).await.unwrap();
        exchange(&a, &one, |_| {}).await.unwrap();
        assert!(one.get(&dir, &filename).await.unwrap().is_some());
        let mut received = 0;
        exchange(&a, &one, |_| received += 1).await.unwrap();
        assert_eq!(
            received, 0,
            "verified unchanged files should require no download"
        );
    });
}
#[test]
fn damaged_document_blocks_overwrite_and_keeps_local_state() {
    let (_s, remote) = dav();
    block_on(async {
        let db = database();
        let d = db
            .create(Kind::Note, &[field("title", "Personal note")])
            .unwrap();
        exchange(&db, &remote, |_| {}).await.unwrap();
        let filename = format!("{}.pack", &d.id[..1]);
        let path = ResourcePath::from_segments(["day-plan-v2", &filename], false).unwrap();
        remote
            .client()
            .put(&path, b"truncated".to_vec(), Condition::Unconditional)
            .await
            .unwrap();
        let healthy = loop {
            let item = db
                .create(
                    Kind::Task,
                    &[field("title", "Unaffected task"), field("done", "1")],
                )
                .unwrap();
            if item.id[..1] != d.id[..1] {
                break item;
            }
        };
        assert_eq!(exchange(&db, &remote, |_| {}).await, Err(Failure::Data));
        assert_eq!(db.get(&d.id).unwrap().unwrap(), d);
        let receiver = database();
        assert_eq!(
            exchange(&receiver, &remote, |_| {}).await,
            Err(Failure::Data)
        );
        assert_eq!(receiver.get(&healthy.id).unwrap(), Some(healthy));
        assert!(receiver.get(&d.id).unwrap().is_none());
        assert_eq!(
            remote.client().get(&path, None).await.unwrap().body,
            b"truncated"
        );
    });
}
#[test]
fn changing_or_disconnecting_the_only_account_keeps_documents_and_resets_receipts() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("account-fixture.sqlite");
    let first = Account {
        url: "https://first.invalid/planner/".into(),
        username: "owner".into(),
        folder: Some("planner".into()),
    };
    let second = Account {
        url: "https://second.invalid/team/".into(),
        username: "member".into(),
        folder: Some("team".into()),
    };
    let d = {
        let db = Database::open(Sqlite::at(&path)).unwrap();
        db.set_account(Some(&first)).unwrap();
        let d = db
            .create(Kind::Note, &[field("title", "Offline note")])
            .unwrap();
        let (_server, dav) = dav();
        block_on(exchange(&db, &dav, |_| {})).unwrap();
        assert_eq!(db.collection().pending().unwrap(), 0);
        db.set_account(Some(&second)).unwrap();
        assert_eq!(db.collection().pending().unwrap(), 1);
        d
    };
    let db = Database::open(Sqlite::at(&path)).unwrap();
    assert_eq!(db.account().unwrap(), Some(second.clone()));
    let (_server, dav) = dav();
    block_on(exchange(&db, &dav, |_| {})).unwrap();
    assert_eq!(db.collection().pending().unwrap(), 0);
    db.set_account(None).unwrap();
    assert_eq!(db.account().unwrap(), None);
    assert_eq!(db.collection().pending().unwrap(), 1);
    assert_eq!(db.get(&d.id).unwrap(), Some(d));
}
#[test]
fn legacy_sync_continues_only_when_the_saved_folder_is_unambiguous() {
    use day_persistence::{ModelContainer, Schema};
    for count in 0..=2 {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("legacy-fixture.sqlite");
        let old = ModelContainer::open(Sqlite::at(&path), Schema::default()).unwrap();
        old.try_with_connection(|c| {
            c.execute_batch("CREATE TABLE planner_server(url TEXT PRIMARY KEY, username TEXT NOT NULL);")?;
            for index in 0..count {
                c.execute_batch(&format!("INSERT INTO planner_server VALUES('https://host{index}.invalid/plans/', 'user');"))?;
            }
            Ok(())
        }).unwrap();
        drop(old);
        let db = Database::open(Sqlite::at(&path)).unwrap();
        let expected = (count == 1).then(|| Account {
            url: "https://host0.invalid/plans/".into(),
            username: "user".into(),
            folder: None,
        });
        assert_eq!(db.account().unwrap(), expected);
        drop(db);
        assert_eq!(
            Database::open(Sqlite::at(&path))
                .unwrap()
                .account()
                .unwrap(),
            expected
        );
    }
}

#[test]
fn add_button_keeps_a_white_glyph_on_dark_and_bright_accents() {
    use day::prelude::Color;
    for rgb in [0x398cff, 0x286b68, 0x72cec4, 0xffffff, 0] {
        let fill = crate::navigation::add_button_fill(Color::hex(rgb));
        assert_eq!(fill.on_fill(), Color::WHITE);
        assert!(fill.contrast(Color::WHITE) >= 5.0);
    }
}
#[test]
fn edit_invalidates_the_verified_page_receipt() {
    let db = database();
    let a = db
        .create(Kind::Task, &[field("title", "Original")])
        .unwrap();
    let (_server, dav) = dav();
    block_on(exchange(&db, &dav, |_| {})).unwrap();
    assert_eq!(db.collection().pending().unwrap(), 0);
    db.edit(&a.id, &[field("done", "1")]).unwrap();
    assert_eq!(db.collection().pending().unwrap(), 1);
}
#[test]
fn competing_conditional_put_never_clobbers_the_newer_version() {
    let (_s, remote) = dav();
    block_on(async {
        let dir = ["fixture".to_owned()];
        remote.ensure_directory(&dir).await.unwrap();
        assert!(remote.replace(&dir, "state", None, vec![1]).await.unwrap());
        let first = remote.version(&dir, "state").await.unwrap().unwrap();
        assert!(
            remote
                .replace(&dir, "state", Some(&first.validator), vec![2])
                .await
                .unwrap()
        );
        assert!(
            !remote
                .replace(&dir, "state", Some(&first.validator), vec![3])
                .await
                .unwrap()
        );
        assert!(!remote.replace(&dir, "state", None, vec![4]).await.unwrap());
        assert_eq!(remote.get(&dir, "state").await.unwrap(), Some(vec![2]));
    });
}

#[test]
fn ambiguous_acknowledgement_and_contended_writes_converge_without_replaying_edits() {
    use day_sync::documents::reconcile;
    use day_webdav::http::{
        self,
        simulation::{Reply, Simulation},
        transport::PreparedBody,
    };
    use std::sync::{Arc, Mutex};
    for lose_ack in [false, true] {
        let base = task();
        let mut local = base.clone();
        local.set(A, "done", "1".into()).unwrap();
        let mut rival = base.clone();
        rival.set(B, "body", "Another device".into()).unwrap();
        let bytes = rival.encode().unwrap();
        let state = Arc::new(Mutex::new((base.encode().unwrap(), 0u8, 0u32)));
        let shared = state.clone();
        let sim = Simulation::default();
        sim.handle(
            |_, _| true,
            move |req| {
                let mut server = shared.lock().unwrap();
                let tag = format!("\"revision-{}\"", server.1);
                if req.method.as_str() == "GET" {
                    return Ok(Reply::new(200, server.0.clone()).header("ETag", &tag));
                }
                assert_eq!(req.method.as_str(), "PUT");
                assert!(
                    req.headers
                        .iter()
                        .any(|(k, v)| k.eq_ignore_ascii_case("If-Match") && v == &tag)
                );
                server.2 += 1;
                if server.2 == 1 {
                    server.0 = bytes.clone();
                    server.1 += 1;
                    return Ok(Reply::new(412, vec![]));
                }
                let PreparedBody::Bytes(b) = req.body else {
                    panic!("fixture expected buffered document")
                };
                server.0 = b.as_ref().clone();
                server.1 += 1;
                if lose_ack {
                    Err(http::HttpError::Connect)
                } else {
                    Ok(Reply::new(204, vec![]))
                }
            },
        );
        let session = http::Session::new();
        session.set_simulation(Some(sim));
        let remote = WebDavStore::new(
            Client::builder(Endpoint::new("https://fixture.invalid/dav/").unwrap())
                .session(session)
                .build(),
        );
        let got = block_on(reconcile(&remote, &[], "fixture.json", |other| {
            let doc = Document::decode(ID, other.unwrap()).unwrap();
            local = local.join(&doc).unwrap();
            Ok(local.encode().unwrap())
        }))
        .unwrap();
        let merged = Document::decode(ID, &got.bytes).unwrap();
        assert!(merged.flag("done"));
        assert_eq!(merged.get("body"), "Another device");
        assert_eq!(state.lock().unwrap().2, 2);
    }
}

#[test]
fn scheduling_views_distinguish_activation_deadlines_and_evening_rollover() {
    let mut d = task();
    let library = Library::new();
    let today = "2026-05-01";
    assert!(in_scope(&d, "inbox", &library, today));
    assert!(!in_scope(&d, "anytime", &library, today));
    d.set(A, "day", "anytime".into()).unwrap();
    d.set(A, "due", "2026-05-05".into()).unwrap();
    assert!(in_scope(&d, "anytime", &library, today));
    assert!(in_scope(&d, "upcoming", &library, today));
    d.set(A, "day", "2026-05-03".into()).unwrap();
    assert_eq!(d.upcoming(today), Some("2026-05-03"));
    assert!(!in_scope(&d, "anytime", &library, today));
    assert!(in_scope(&d, "today", &library, "2026-05-04"));
    d.set(A, "day", "someday".into()).unwrap();
    assert!(in_scope(&d, "someday", &library, today));
    assert!(!in_scope(&d, "anytime", &library, today));
    d.set(A, "day", "evening:2026-05-01".into()).unwrap();
    assert!(d.evening(today));
    assert!(in_scope(&d, "today", &library, "2026-05-02"));
    assert!(!d.evening("2026-05-02"));
}

#[test]
fn offline_recurring_completion_converges_with_one_next_task_and_checklist() {
    use day::datetime::DayDate;
    for reverse in [false, true] {
        block_on(async {
            let (_server, store) = dav();
            let a = database();
            let b = database();
            let item = a
                .create(
                    Kind::Task,
                    &[
                        field("title", "Monthly review"),
                        field("day", "2028-01-31"),
                        field("due", "2028-02-01"),
                        field("repeat", "monthly"),
                    ],
                )
                .unwrap();
            a.create(
                Kind::Step,
                &[
                    field("title", "Read report"),
                    field("done", "1"),
                    field("parent", &item.id),
                ],
            )
            .unwrap();
            exchange(&a, &store, |_| {}).await.unwrap();
            exchange(&b, &store, |_| {}).await.unwrap();
            let date = DayDate::new(2028, 1, 31).unwrap();
            for db in [&a, &b] {
                db.complete(&item.id, true, date).unwrap();
            }
            let order = if reverse { [&b, &a, &b] } else { [&a, &b, &a] };
            for db in order {
                exchange(db, &store, |_| {}).await.unwrap();
            }
            let docs = a.load().unwrap();
            assert_eq!(docs, b.load().unwrap());
            assert_eq!(docs.len(), 4);
            let next = &docs[&crate::model::next_id(&item.id, "next")];
            assert_eq!(next.get("day"), "2028-02-29");
            assert_eq!(next.get("due"), "2028-03-01");
            assert_eq!(docs[&item.id].get("logged"), "2028-01-31");
            assert!(!next.flag("done"));
            assert!(
                docs.values()
                    .any(|d| d.kind == Kind::Step && d.get("parent") == next.id && !d.flag("done"))
            );
            a.complete(&item.id, false, date).unwrap();
            a.complete(&item.id, true, date).unwrap();
            assert_eq!(a.load().unwrap().len(), 4);
        });
    }
}

#[test]
fn fixed_schedule_catches_up_and_preserves_month_end_with_open_copies() {
    use day::datetime::DayDate;
    let date = |s| DayDate::parse_iso(s).unwrap();
    let db = Database::open(Sqlite::memory()).unwrap();
    let (plan, checklist) = db
        .capture(
            Kind::Task,
            &[
                field("title", "Inspect the monthly readings"),
                field("anchor", "2028-01-31"),
                field("day", "2028-01-31"),
                field("due", "2028-02-01"),
                field("repeat", "monthly"),
            ],
            "Check gauge\nRecord value",
        )
        .unwrap();
    assert_eq!(checklist.len(), 2);
    db.regular(&plan.id, date("2028-03-31")).unwrap();
    assert!(db.regular(&plan.id, date("2028-03-31")).unwrap().is_empty());
    let lib = db.load().unwrap();
    assert_eq!(lib[&plan.id].start(), Some("2028-04-30"));
    for (when, deadline) in [
        ("2028-01-31", "2028-02-01"),
        ("2028-02-29", "2028-03-01"),
        ("2028-03-31", "2028-04-01"),
    ] {
        let id = crate::model::next_id(&plan.id, when);
        assert_eq!(lib[&id].get("due"), deadline);
        assert!(!lib[&id].fixed() && !lib[&id].flag("done"));
        assert_eq!(lib.values().filter(|s| s.get("parent") == id).count(), 2);
    }
    db.complete(&plan.id, true, date("2028-04-01")).unwrap();
    assert_eq!(
        db.get(&plan.id).unwrap().unwrap().start(),
        Some("2028-05-31")
    );
    assert!(
        db.get(&crate::model::next_id(&plan.id, "2028-04-30"))
            .unwrap()
            .unwrap()
            .flag("done")
    );
}

#[test]
fn quick_entry_rolls_back_the_task_and_every_step_on_invalid_input() {
    let db = Database::open(Sqlite::memory()).unwrap();
    let invalid = format!("Valid step\n{}", "x".repeat(4100));
    assert!(
        db.capture(Kind::Task, &[field("title", "Synthetic capture")], &invalid)
            .is_err()
    );
    assert!(db.load().unwrap().is_empty());
}

#[test]
fn project_status_and_inherited_tags_follow_the_active_hierarchy() {
    let db = Database::open(Sqlite::memory()).unwrap();
    let area = db
        .create(
            Kind::Group,
            &[field("title", "Survey"), field("tag:fieldwork", "1")],
        )
        .unwrap();
    let project = db
        .create(
            Kind::List,
            &[
                field("title", "Coast"),
                field("parent", &area.id),
                field("day", "2028-04-12"),
            ],
        )
        .unwrap();
    let task = db
        .create(
            Kind::Task,
            &[
                field("title", "Pack"),
                field("parent", &project.id),
                field("day", "2028-04-12"),
            ],
        )
        .unwrap();
    let day = day::datetime::DayDate::parse_iso("2028-04-12").unwrap();
    let lib = db.load().unwrap();
    for d in [&task, &project] {
        assert!(in_scope(d, "tag:fieldwork", &lib, "2028-04-12"));
        assert!(in_scope(d, "today", &lib, "2028-04-12"));
    }
    db.finish(&project.id, "cancelled", day).unwrap();
    let lib = db.load().unwrap();
    assert!(in_scope(&lib[&project.id], "logbook", &lib, "2028-04-12"));
    assert!(!in_scope(&task, "today", &lib, "2028-04-12"));
    db.complete(&project.id, false, day).unwrap();
    assert!(in_scope(&task, "today", &db.load().unwrap(), "2028-04-12"));
}

#[test]
fn recurring_project_recreates_headings_and_nested_checklists_with_relative_dates() {
    let db = Database::open(Sqlite::memory()).unwrap();
    let project = db
        .create(
            Kind::List,
            &[
                field("title", "Campaign"),
                field("repeat", "weekly"),
                field("day", "2028-05-04"),
            ],
        )
        .unwrap();
    let heading = db
        .create(
            Kind::Heading,
            &[field("title", "Prep"), field("parent", &project.id)],
        )
        .unwrap();
    let (task, _) = db
        .capture(
            Kind::Task,
            &[
                field("title", "Measure"),
                field("day", "evening:2028-05-05"),
                field("parent", &project.id),
                field("heading", &heading.id),
            ],
            "Check instruments",
        )
        .unwrap();
    db.complete(
        &project.id,
        true,
        day::datetime::DayDate::parse_iso("2028-05-04").unwrap(),
    )
    .unwrap();
    let library = db.load().unwrap();
    let next = crate::model::next_id(&project.id, "next");
    let copy = &library[&crate::model::next_id(&next, &task.id)];
    assert_eq!(copy.get("parent"), next);
    assert_eq!(
        copy.get("heading"),
        crate::model::next_id(&next, &heading.id)
    );
    assert_eq!(copy.get("day"), "evening:2028-05-12");
    assert!(library.values().any(|s| s.kind == Kind::Step
        && s.get("parent") == copy.id
        && s.get("title") == "Check instruments"));
}

#[test]
fn capture_links_decode_checklists_and_keep_normal_planner_routes() {
    let draft = crate::from_link(
        "dayplan://add?title=Read+notes&notes=Caf%C3%A9&checklist-items=First%0ASecond",
    )
    .unwrap();
    assert_eq!(draft.title, "Read notes");
    assert_eq!(draft.notes, "Café");
    assert_eq!(draft.checklist, "First\nSecond");
    assert!(crate::from_link("dayplan://today").is_none());
}
