// Copyright © The Daybrite Project
// SPDX-License-Identifier: GPL-2.0-or-later
use crate::{database::Database, model::Document};
use day_sync::{
    StoreError, StoreErrorKind,
    documents::{DocumentStore, ExchangeError, ExchangeReport},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Storage,
    Data,
    Access,
    Network,
    Retry(u64),
    Metered,
    DataSaver,
    Quota,
    Server,
    Credentials,
}

impl From<StoreError> for Failure {
    fn from(e: StoreError) -> Self {
        match e.kind {
            StoreErrorKind::Unauthorized | StoreErrorKind::Forbidden => Self::Access,
            StoreErrorKind::InsufficientStorage => Self::Quota,
            StoreErrorKind::Unavailable => match std::error::Error::source(&e)
                .and_then(|source| source.downcast_ref::<day_sync_webdav::webdav::Error>())
                .map(day_sync_webdav::webdav::Error::diagnostic_code)
                .as_deref()
            {
                Some("network.expensive") => Self::Metered,
                Some("network.constrained") => Self::DataSaver,
                _ => Self::Network,
            },
            StoreErrorKind::Invalid => Self::Data,
            _ => Self::Server,
        }
    }
}

pub async fn exchange(
    db: &Database,
    store: &dyn DocumentStore,
    imported: impl FnMut(Vec<Document>),
) -> Result<ExchangeReport, Failure> {
    db.collection()
        .exchange(store, imported)
        .await
        .map_err(|e| match e {
            ExchangeError::Local(_) => Failure::Storage,
            ExchangeError::Remote(e) => {
                if let Some(delay) = e.retry_after {
                    Failure::Retry(delay.as_secs())
                } else {
                    e.into()
                }
            }
        })
}
