// Copyright © The Daybrite Project
// SPDX-License-Identifier: GPL-2.0-or-later
use crate::{
    database::Account,
    res,
    scene::Scene,
    sync::{Failure, exchange},
};
use day::prelude::*;
use day_piece_settings::{Group, Section, rows};
use day_piece_webdav_settings::activity::{MANUAL_LIMITED_NETWORKS, sync_policy};
use day_piece_webdav_settings::{AccountFields, Labels, SectionLabels, account_sections};
use day_sync_webdav::{
    WebDavStore,
    webdav::{Authentication, Client, Endpoint, Error, Policy},
};

fn store(url: &str, user: &str, password: String, policy: Policy) -> Result<WebDavStore, Failure> {
    let endpoint = Endpoint::new(url).map_err(|_| Failure::Server)?;
    Ok(WebDavStore::new(
        Client::builder(endpoint)
            .authentication(Authentication::Basic {
                username: user.into(),
                password,
            })
            .policy(policy)
            .build(),
    ))
}
#[cfg(not(target_arch = "wasm32"))]
fn key(url: &str, user: &str) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write;
    let digest = Sha256::digest(format!("{url}\0{user}").as_bytes());
    let mut key = String::from("planner-");
    for byte in digest {
        let _ = write!(key, "{byte:02x}");
    }
    key
}

fn report(e: Failure) -> String {
    match e {
        Failure::Storage => res::str::storage_failed(),
        Failure::Data => res::str::sync_invalid(),
        Failure::Access => res::str::sync_access(),
        Failure::Network | Failure::Retry(_) => res::str::sync_network(),
        Failure::Metered | Failure::DataSaver if MANUAL_LIMITED_NETWORKS.get_untracked() => {
            res::str::dav_restricted_manual(res::str::sync_now().format())
        }
        Failure::Metered => res::str::dav_metered(),
        Failure::DataSaver => res::str::dav_data_saver(),
        Failure::Quota => res::str::sync_quota(),
        Failure::Server => res::str::sync_server(),
        Failure::Credentials => res::str::sync_credentials(),
    }
    .format()
}
fn saved_password(sc: Scene) -> String {
    if let Some(p) = sc.password.get_untracked() {
        return p;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(a) = sc.account.get_untracked()
        && !crate::walkthrough()
        && let Ok(s) = day_part_keychain::get(&key(&a.url, &a.username))
    {
        return s.as_str().unwrap_or_default().to_owned();
    }
    String::new()
}

async fn password(sc: Scene, account: &Account) -> Result<String, Failure> {
    if let Some(p) = sc.password.get_untracked() {
        return Ok(p);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let reason = res::str::credential_reason().format();
        let secret = day_part_keychain::get_future(&key(&account.url, &account.username), &reason)
            .await
            .map_err(|_| Failure::Credentials)?;
        secret
            .as_str()
            .map(str::to_owned)
            .ok_or(Failure::Credentials)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = account;
        Err(Failure::Credentials)
    }
}

pub fn sync(sc: Scene) {
    start_sync(sc, true);
}

pub fn automatic_sync(sc: Scene) {
    start_sync(sc, false);
}

fn start_sync(sc: Scene, manual: bool) {
    if sc.busy.get_untracked() {
        return;
    }
    let Some(account) = sc.account.get_untracked() else {
        return;
    };
    sc.busy.set(true);
    sc.schedule.update(day_sync::schedule::Schedule::started);
    sc.sync_message.set(res::str::syncing().format());
    sc.owner.enter(|| {
        day::task(async move {
            let result = async {
                let p = password(sc, &account).await?;
                let store = store(&account.url, &account.username, p, sync_policy(manual))?;
                exchange(&sc.db.get_untracked(), &store, |docs| {
                    sc.library
                        .update(|lib| lib.extend(docs.into_iter().map(|d| (d.id.clone(), d))));
                })
                .await
            }
            .await;
            sc.schedule.update(|schedule| match &result {
                Ok(r) => {
                    schedule.succeeded(r.pages > 0);
                    if r.pending > 0 {
                        schedule.edited();
                    }
                }
                Err(Failure::Retry(wait)) => schedule.failed(*wait),
                Err(Failure::Network | Failure::Storage) => schedule.failed(0),
                Err(_) => schedule.failed(60),
            });
            sc.sync_message.set(match result {
                Err(e @ (Failure::Metered | Failure::DataSaver)) => report(e),
                Err(e) => res::str::server_problem(res::str::ServerProblem {
                    server: account.url,
                    reason: report(e),
                })
                .format(),
                Ok(r) if r.pending > 0 => res::str::sync_pending().format(),
                Ok(_) => res::str::synced().format(),
            });
            sc.busy.set(false);
        })
    });
}

fn connection_error(error: Error) -> Failure {
    match error {
        Error::Status {
            status: 401 | 403, ..
        } => Failure::Access,
        Error::Status { status: 507, .. } => Failure::Quota,
        Error::Transport { .. } | Error::Deferred(_) => Failure::Network,
        _ => Failure::Server,
    }
}

async fn verify_folder(client: &Client, create_missing: bool) -> Result<(), Failure> {
    client
        .check_document_folder(create_missing)
        .await
        .map_err(|e| {
            day::debug!(
                "WebDAV enrollment {:?} failed ({})",
                e.step,
                e.source.diagnostic_code()
            );
            connection_error(e.source)
        })
}

fn forget_credential(previous: Option<&Account>, next: Option<&Account>) {
    #[cfg(not(target_arch = "wasm32"))]
    if !crate::walkthrough()
        && let Some(old) = previous
        && !next.is_some_and(|new| new.url == old.url && new.username == old.username)
    {
        let _ = day_part_keychain::remove(&key(&old.url, &old.username));
    }
    #[cfg(target_arch = "wasm32")]
    let _ = (previous, next);
}

fn connect(
    sc: Scene,
    changing: Signal<bool>,
    url: String,
    folder: String,
    username: String,
    p: String,
) {
    if sc.busy.get_untracked() {
        return;
    }
    // Account verification is explicit and separate from the ensuing sync.
    let verification = Policy {
        allow_expensive: true,
        allow_constrained: true,
        ..Policy::default()
    };
    let Ok(store) = store(&url, &username, p.clone(), verification) else {
        sc.sync_message.set(res::str::url_hint().format());
        return;
    };
    let account = Account {
        url: store.client().endpoint().as_str().to_owned(),
        username,
        folder: Some(folder),
    };
    let previous = sc.account.get_untracked();
    let create_missing = previous.as_ref().is_none_or(|a| a.url != account.url)
        && account.folder.as_deref().is_some_and(|f| !f.is_empty());
    sc.busy.set(true);
    sc.sync_message.set(res::str::checking().format());
    sc.owner.enter(|| {
        day::task(async move {
            let result = async {
                verify_folder(store.client(), create_missing).await?;
                #[cfg(not(target_arch = "wasm32"))]
                if !crate::walkthrough() {
                    day_part_keychain::set(
                        &key(&account.url, &account.username),
                        &day_part_keychain::Secret::from(p.as_str()),
                        day_part_keychain::Protection::WhenUnlocked,
                    )
                    .map_err(|_| Failure::Credentials)?;
                }
                if sc.db.get_untracked().set_account(Some(&account)).is_err() {
                    // Discard the provisional secret for a new identity. The previous account is still active.
                    forget_credential(Some(&account), previous.as_ref());
                    return Err(Failure::Storage);
                }
                forget_credential(previous.as_ref(), Some(&account));
                sc.password.set(Some(p));
                sc.account.set(Some(account));
                changing.set(false);
                Ok(())
            }
            .await;
            sc.busy.set(false);
            match result {
                Ok(()) => sync(sc),
                Err(e) => sc.sync_message.set(report(e)),
            }
        })
    });
}

fn disconnect(sc: Scene, changing: Signal<bool>) {
    if sc.busy.get_untracked() {
        return;
    }
    if sc.db.get_untracked().set_account(None).is_err() {
        sc.sync_message.set(report(Failure::Storage));
        return;
    }
    forget_credential(sc.account.get_untracked().as_ref(), None);
    sc.password.set(None);
    sc.account.set(None);
    changing.set(false);
    sc.sync_message.set(res::str::disconnected().format());
}

pub fn settings(sc: Scene) -> Group {
    let changing = Signal::new(false);
    let configured = move || !changing.get() && sc.account.with(Option::is_some);
    let busy = move || sc.busy.get();
    let sections = account_sections(
        move || {
            let current = sc.account.get().filter(|_| !changing.get());
            match current {
                Some(a) => {
                    // Legacy accounts stored the full collection URL. Preserve its exact
                    // spelling; the shared form checks that the split round-trips.
                    let folder = a.folder.or_else(|| {
                        a.url
                            .trim_end_matches('/')
                            .rsplit('/')
                            .next()
                            .map(str::to_owned)
                    });
                    AccountFields {
                        endpoint: a.url,
                        saved_folder: folder,
                        default_folder: "Day-Plan",
                        username: a.username,
                    }
                }
                None => AccountFields {
                    endpoint: String::new(),
                    saved_folder: None,
                    default_folder: "Day-Plan",
                    username: String::new(),
                },
            }
        },
        move || {
            if configured() {
                saved_password(sc)
            } else {
                String::new()
            }
        },
        configured,
        busy,
        SectionLabels {
            server_section: res::str::dav_server(),
            account_section: res::str::dav_account(),
            help: res::str::server_intro(),
            manual_networks: res::str::dav_manual_limited_networks(),
            manual_networks_note: res::str::dav_manual_limited_networks_note(),
            fields: Labels {
                endpoint: res::str::server_url(),
                folder: res::str::dav_folder(),
                invalid_address: res::str::url_hint(),
                username: res::str::username(),
                password: res::str::password(),
                connect: res::str::connect(),
                update: res::str::update_credentials(),
            },
        },
        move |url, folder, user, password| connect(sc, changing, url, folder, user, password),
    );
    let mut group = Group::new("webdav", res::str::servers()).icon(res::vectors::cloud);
    for section in sections {
        group = group.section(section);
    }
    group.section(
        Section::new()
            .row(rows::custom(move || {
                switch(busy, move |working| {
                    label(move || {
                        let message = sc.sync_message.get();
                        if message.is_empty() {
                            res::str::no_sync_folder().format()
                        } else {
                            message
                        }
                    })
                    .secondary()
                    .id(if *working {
                        day::id!(sync_progress)
                    } else {
                        day::id!(sync_status)
                    })
                })
            }))
            .row(
                rows::action(res::str::sync_now(), move || sync(sc))
                    .enabled(move || configured() && !busy())
                    .id(day::id!(sync_now)),
            )
            .row(
                rows::action(
                    move || {
                        if changing.get() {
                            res::str::cancel_change()
                        } else {
                            res::str::change_folder()
                        }
                        .format()
                    },
                    move || changing.update(|value| *value = !*value),
                )
                .enabled(move || sc.account.with(Option::is_some) && !busy())
                .id(day::id!(change_folder)),
            )
            .row(
                rows::action(res::str::disconnect(), move || disconnect(sc, changing))
                    .enabled(move || configured() && !busy())
                    .id(day::id!(disconnect)),
            ),
    )
}

#[test]
fn limited_networks_defer_automatic_sync_and_respect_manual_opt_out() {
    use day_sync::Store;
    use day_sync_webdav::webdav::http::{
        self,
        simulation::{Conditions, Reply, Simulation},
    };

    day_piece_settings::install_store(day_piece_settings::MemoryStore::default());
    let sim = Simulation::new();
    sim.handle(|_, _| true, |_| Ok(Reply::new(200, b"fixture")));
    let get = |manual| {
        let session = http::Session::new();
        session.set_simulation(Some(sim.clone()));
        let dav = WebDavStore::new(
            Client::builder(Endpoint::new("https://fixture.invalid/dav/").unwrap())
                .session(session)
                .policy(sync_policy(manual))
                .build(),
        );
        futures_lite::future::block_on(dav.get(&[], "fixture")).map_err(Failure::from)
    };
    for (expensive, failure) in [(true, Failure::Metered), (false, Failure::DataSaver)] {
        sim.set_conditions(Conditions {
            network: http::NetworkConditions {
                expensive: Some(expensive),
                constrained: Some(!expensive),
            },
            ..Conditions::default()
        });
        assert_eq!(get(true).unwrap().unwrap(), b"fixture");
        assert_eq!(get(false), Err(failure));
        MANUAL_LIMITED_NETWORKS.set(false);
        assert_eq!(get(true), Err(failure));
        MANUAL_LIMITED_NETWORKS.reset();
    }
    assert_eq!(sim.requests().len(), 2);
}
