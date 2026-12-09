// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The eleven originally constructed DataRowHandler subclasses. Uncalled CRUD
//! is not enabled by these constructor receipts or confused with initialization.
use super::contacts_database::ContactsDatabaseHelper;
use super::contacts_initialization::{
    ContactAggregator, NameSplitter, PostalSplitter, StructuredNameLookupBuilder,
};
use super::contacts_provider::{lock, required, ContactsProvider2};
use super::photo_store::PhotoStore;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

#[allow(dead_code)] // Original cache entry shape; row mutation consumers remain unpaired.
pub(crate) struct GroupIdCacheEntry {
    pub(crate) account_id: i64,
    pub(crate) source_id: Option<Vec<u16>>,
    pub(crate) group_id: i64,
}
pub(crate) type GroupCache = Arc<Mutex<Vec<(Vec<u16>, Vec<GroupIdCacheEntry>)>>>;
pub(crate) type HandlerMap = Arc<Mutex<Vec<(Vec<u16>, Arc<DataRowHandler>)>>>;

#[allow(dead_code)] // Actual constructed subclass captures, retained through owner destruction.
pub(crate) enum Kind {
    Email {
        type_column: &'static str,
        label_column: &'static str,
    },
    Im {
        type_column: &'static str,
        label_column: &'static str,
    },
    Organization {
        type_column: &'static str,
        label_column: &'static str,
    },
    Phone {
        type_column: &'static str,
        label_column: &'static str,
    },
    Nickname,
    StructuredName {
        splitter: Arc<NameSplitter>,
        lookup: Arc<StructuredNameLookupBuilder>,
    },
    Postal {
        splitter: Arc<PostalSplitter>,
    },
    Group {
        same_cache: GroupCache,
    },
    Photo {
        store: Arc<PhotoStore>,
        max_display: i32,
        max_thumbnail: i32,
    },
    Note,
    Identity,
}
#[allow(dead_code)] // Preserve real helper/aggregator/callback captures, without fake CRUD reads.
pub(crate) struct DataRowHandler {
    pub(crate) context: Context,
    pub(crate) helper: Arc<ContactsDatabaseHelper>,
    pub(crate) aggregator: Arc<ContactAggregator>,
    pub(crate) mime_type: Vec<u16>,
    pub(crate) kind: Kind,
}
fn hash(key: &[u16]) -> i32 {
    key.iter().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
    })
}
fn insert(
    map: &HandlerMap,
    mime_type: &str,
    context: &Context,
    helper: &Arc<ContactsDatabaseHelper>,
    aggregator: &Arc<ContactAggregator>,
    kind: Kind,
) {
    // Each constructor keeps the SAME helper/aggregator, and the map owns that
    // particular subclass allocation; it is not a centralized delegate service.
    let mime_type: Vec<_> = mime_type.encode_utf16().collect();
    let object = Arc::new(DataRowHandler {
        context: context.clone(),
        helper: helper.clone(),
        aggregator: aggregator.clone(),
        mime_type: mime_type.clone(),
        kind,
    });
    let mut entries = lock(map);
    let index = entries
        .iter()
        .position(|(key, _)| hash(key) > hash(&mime_type))
        .unwrap_or(entries.len());
    entries.insert(index, (mime_type, object));
}
pub(crate) fn initialize(
    provider: &Arc<ContactsProvider2>,
    profile: bool,
) -> Result<(), CallbackFailure> {
    let map: HandlerMap = Arc::new(Mutex::new(Vec::new()));
    // The empty map assignment precedes every constructor and survives later
    // failure. Never replace this original partial commit with an atomic batch.
    if profile {
        lock(&provider.fields).profile_handlers = Some(map.clone());
    } else {
        lock(&provider.fields).contacts_handlers = Some(map.clone());
    }
    let helper = if profile {
        provider.profile_helper()?
    } else {
        provider.helper()?
    };
    let aggregator = if profile {
        lock(&provider.fields).profile_aggregator.clone()
    } else {
        lock(&provider.fields).contacts_aggregator.clone()
    };
    let aggregator = required(aggregator)?;
    let context = provider.context()?;
    insert(
        &map,
        "vnd.android.cursor.item/email_v2",
        &context,
        &helper,
        &aggregator,
        Kind::Email {
            type_column: "data2",
            label_column: "data3",
        },
    );
    insert(
        &map,
        "vnd.android.cursor.item/im",
        &context,
        &helper,
        &aggregator,
        Kind::Im {
            type_column: "data2",
            label_column: "data3",
        },
    );
    insert(
        &map,
        "vnd.android.cursor.item/organization",
        &context,
        &helper,
        &aggregator,
        Kind::Organization {
            type_column: "data2",
            label_column: "data3",
        },
    );
    insert(
        &map,
        "vnd.android.cursor.item/phone_v2",
        &context,
        &helper,
        &aggregator,
        Kind::Phone {
            type_column: "data2",
            label_column: "data3",
        },
    );
    insert(
        &map,
        "vnd.android.cursor.item/nickname",
        &context,
        &helper,
        &aggregator,
        Kind::Nickname,
    );
    let splitter = required(lock(&provider.fields).name_splitter.clone())?;
    let lookup = required(lock(&provider.fields).name_lookup.clone())?;
    insert(
        &map,
        "vnd.android.cursor.item/name",
        &context,
        &helper,
        &aggregator,
        Kind::StructuredName { splitter, lookup },
    );
    let splitter = required(lock(&provider.fields).postal_splitter.clone())?;
    insert(
        &map,
        "vnd.android.cursor.item/postal-address_v2",
        &context,
        &helper,
        &aggregator,
        Kind::Postal { splitter },
    );
    insert(
        &map,
        "vnd.android.cursor.item/group_membership",
        &context,
        &helper,
        &aggregator,
        Kind::Group {
            same_cache: provider.group_cache.clone(),
        },
    );
    let store = if profile {
        lock(&provider.fields).profile_photo_store.clone()
    } else {
        lock(&provider.fields).contacts_photo_store.clone()
    };
    let store = required(store)?;
    // Preserve getMaxDisplayPhotoDim before getMaxThumbnailDim. The first call
    // performs the original PhotoProcessor static snapshot, including memory.
    let max_display = super::photo_dimensions::max_display()?;
    let max_thumbnail = super::photo_dimensions::max_thumbnail()?;
    insert(
        &map,
        "vnd.android.cursor.item/photo",
        &context,
        &helper,
        &aggregator,
        Kind::Photo {
            store,
            max_display,
            max_thumbnail,
        },
    );
    insert(
        &map,
        "vnd.android.cursor.item/note",
        &context,
        &helper,
        &aggregator,
        Kind::Note,
    );
    insert(
        &map,
        "vnd.android.cursor.item/identity",
        &context,
        &helper,
        &aggregator,
        Kind::Identity,
    );
    Ok(())
}
