// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native-only typed carriers for Android's shared ContentProvider path.

#![allow(missing_docs)]

use std::collections::BTreeMap;
pub use native_content_error::ContentError;

/// Owned provider-returned descriptor. The Framework Binder/PFD adapter closes it on drop.
/// This contract contains no descriptor or Provider authority.
pub trait ContentFileDescriptor: Send + 'static {
    fn raw_fd(&self) -> i32;
}

pub const USER_ALL: i32 = -1;
pub const USER_CURRENT: i32 = -2;
pub const USER_NULL: i32 = -10_000;

pub const NOTIFY_SYNC_TO_NETWORK: u32 = 1 << 0;
pub const NOTIFY_SKIP_NOTIFY_FOR_DESCENDANTS: u32 = 1 << 1;
/// API-34 ContentResolver.NOTIFY_NO_DELAY bypasses only observer background delay.
pub const NOTIFY_NO_DELAY: u32 = 1 << 15;

pub const MODE_READ: u32 = 1 << 0;
pub const MODE_WRITE: u32 = 1 << 1;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ContentUri {
    encoded: String,
    authority: String,
    path_segments: Vec<String>,
    explicit_user_id: Option<i32>,
}

impl ContentUri {
    pub fn parse(value: impl Into<String>) -> Result<Self, ContentError> {
        Self::parse_owned(value.into())
    }

    #[inline(never)]
    fn parse_owned(encoded: String) -> Result<Self, ContentError> {
        let remainder = encoded
            .strip_prefix("content://")
            .ok_or_else(|| ContentError::InvalidUri("URI scheme must be content".to_owned()))?;
        let authority_end = remainder
            .find(|character| matches!(character, '/' | '?' | '#'))
            .unwrap_or(remainder.len());
        let raw_authority = &remainder[..authority_end];
        if raw_authority.is_empty() {
            return Err(ContentError::InvalidUri(
                "content URI requires an authority".to_owned(),
            ));
        }
        let (authority, explicit_user_id) = match raw_authority.rsplit_once('@') {
            Some((user, authority)) => {
                if authority.is_empty() {
                    return Err(ContentError::InvalidUri(
                        "content URI has an empty authority after user ID".to_owned(),
                    ));
                }
                // ContentProvider.getUserIdFromAuthority returns USER_NULL on malformed prefixes;
                // the later incoming-user boundary rejects that concrete routing request.
                let user_id = user.parse::<i32>().unwrap_or(USER_NULL);
                (authority.to_owned(), Some(user_id))
            }
            None => (raw_authority.to_owned(), None),
        };
        let tail = &remainder[authority_end..];
        let path_end = tail
            .find(|character| matches!(character, '?' | '#'))
            .unwrap_or(tail.len());
        // ContentProvider.validateIncomingUri collapses repeated separators. Empty components are
        // therefore never observer-tree keys and cannot create a permission-bypass alias.
        let raw_path = &tail[..path_end];
        let path_segments = raw_path
            .split('/')
            .filter(|segment| !segment.is_empty())
            .map(str::to_owned)
            .collect();
        let normalized_path = collapse_path_separators(raw_path);
        let encoded = format!(
            "content://{raw_authority}{normalized_path}{}",
            &tail[path_end..]
        );
        Ok(Self {
            encoded,
            authority,
            path_segments,
            explicit_user_id,
        })
    }

    pub fn authority(&self) -> &str {
        &self.authority
    }

    pub fn path_segments(&self) -> &[String] {
        &self.path_segments
    }

    pub fn user_id_or(&self, default_user_id: i32) -> i32 {
        self.explicit_user_id.unwrap_or(default_user_id)
    }

    pub fn without_user_id(&self) -> Result<Self, ContentError> {
        if self.explicit_user_id.is_none() {
            return Ok(self.clone());
        }
        let raw_authority = self
            .encoded
            .strip_prefix("content://")
            .and_then(|value| {
                value
                    .split(|character| matches!(character, '/' | '?' | '#'))
                    .next()
            })
            .ok_or_else(|| ContentError::InvalidUri(self.encoded.clone()))?;
        let start = "content://".len();
        let end = start + raw_authority.len();
        let mut encoded = self.encoded.clone();
        encoded.replace_range(start..end, &self.authority);
        Self::parse(encoded)
    }

    pub fn observer_segments(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.authority.as_str())
            .chain(self.path_segments.iter().map(String::as_str))
    }

    pub fn encoded(&self) -> &str {
        &self.encoded
    }
}

fn collapse_path_separators(path: &str) -> String {
    let mut normalized = String::with_capacity(path.len());
    let mut previous_slash = false;
    for character in path.chars() {
        if character == '/' {
            if previous_slash {
                continue;
            }
            previous_slash = true;
        } else {
            previous_slash = false;
        }
        normalized.push(character);
    }
    normalized
}

#[derive(Clone, Debug)]
#[cfg_attr(not(target_os = "android"), derive(Eq, PartialEq))]
pub struct ContentAttribution {
    pub calling_pid: i32,
    pub calling_uid: u32,
    pub calling_package: String,
    pub attribution_tag: Option<String>,
    /// Original Context/ContentProviderClient attribution object. Its immutable canonical
    /// fields retain the same Binder tokens/next chain through actual local and remote calls.
    /// Legacy flat metadata APIs do not manufacture a source in the receiving process.
    #[cfg(target_os = "android")]
    pub attribution_source: Option<std::sync::Arc<native_attribution_source_state::StateObject>>,
}

impl ContentAttribution {
    pub fn validate(&self) -> Result<(), ContentError> {
        // A genuine AttributionSource constructor does not reject a nullable/empty package
        // or tag. Package trust is checked at the original AppOps/PermissionChecker points.
        #[cfg(target_os = "android")]
        if self.attribution_source.is_some() { return Ok(()); }
        if self.calling_package.is_empty() || self.calling_package.as_bytes().contains(&0) {
            return Err(ContentError::InvalidAttribution);
        }
        if self
            .attribution_tag
            .as_deref()
            .map_or(false, |tag| tag.as_bytes().contains(&0))
        {
            return Err(ContentError::InvalidAttribution);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ContentValue {
    Null,
    String(String),
    Integer(i64),
    Float(f64),
    Boolean(bool),
    Blob(Vec<u8>),
    /// Bundle String[]: nullable elements and exact UTF-16 code units, including surrogates.
    StringArray(Vec<Option<Vec<u16>>>),
    /// Original Bundle int[]; owned by this value and borrowed only during synchronous views.
    IntArray(Vec<i32>),
    /// Original shared MemoryIntArray object locally, read-only mapping after IPC.
    MemoryIntArray(native_memory_int_array_client::MemoryIntArray),
    /// Original Bundle Parcelable ArrayList. Local calls retain the same list/items;
    /// Binder serialization alone invokes their original Parcelable writers.
    ParcelableList(native_bundle_object_client::ParcelableList),
    /// Same owner-issued Parcelable locally. Binder transport invokes its declared CREATOR
    /// for the actual class name; the Content owner selects its supported declarations.
    Parcelable(native_bundle_object_client::Parcelable),
    /// Original RemoteCallback Parcelable body: its one strong IRemoteCallback Binder.
    /// The RemoteCallback owner alone interprets/dispatches that Binder; this is no callback
    /// registry or arbitrary Parcelable framework. Local copies retain the same identity.
    #[cfg(target_os = "android")]
    RemoteCallback(binder::SpIBinder),
    /// Original Bundle IBinder. A local subclass retains its constructor-issued
    /// same-object declaration; IPC transports only the Binder, never APP data.
    #[cfg(target_os = "android")]
    Binder(BinderObject),
}

/// Original IBinder value with its optional same-process subclass projection.
/// This is no Parcelable/DTO or new identity: equality is the canonical Binder.
#[cfg(target_os = "android")]
#[derive(Clone)]
pub struct BinderObject{
    binder:Option<binder::SpIBinder>,
    logical:Option<native_application_abi::Reference>,
    declaration:Option<native_binder_constructor_abi::Declaration>,
}
#[cfg(target_os = "android")]
impl BinderObject{
    /// # Safety
    /// The declaration was issued for THIS original Binder constructor, or
    /// acquired from its actual resident holder. A remote reference uses None.
    pub unsafe fn from_owned_parts(binder:binder::SpIBinder,
        declaration:Option<native_binder_constructor_abi::Declaration>)->Self{
        Self{binder:Some(binder),logical:None,declaration}}
    /// Same local logical Binder: local Bundle put/get never materializes a peer.
    /// # Safety
    /// logical/declaration belong to the same constructor-issued Framework holder.
    pub unsafe fn from_logical_parts(logical:native_application_abi::Reference,
        declaration:Option<native_binder_constructor_abi::Declaration>)->Self{
        Self{binder:None,logical:Some(logical),declaration}}
    pub fn native_binder(&self)->Option<&binder::SpIBinder>{self.binder.as_ref()}
    pub fn logical_reference(&self)->Option<&native_application_abi::Reference>{self.logical.as_ref()}
    pub fn local_declaration(&self)->Option<&native_binder_constructor_abi::Declaration>{self.declaration.as_ref()}
}
#[cfg(target_os = "android")]
impl PartialEq for BinderObject{fn eq(&self,other:&Self)->bool{
    match(&self.logical,&other.logical){
        (Some(a),Some(b))=>a.same_allocation(b),
        (None,None)=>self.binder==other.binder,
        _=>false,
    }
}}
#[cfg(target_os = "android")]
impl std::fmt::Debug for BinderObject{
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{f.debug_struct("IBinder")
        .field("local_subclass",&self.declaration.is_some()).finish_non_exhaustive()}
}

pub type ContentValues = BTreeMap<String, ContentValue>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContentArguments(pub BTreeMap<String, ContentValue>);

impl ContentArguments {
    /// ContentResolver.createSqlQueryBundle; absent arguments differ from a present empty array.
    pub fn sql_query(selection: Option<&str>, selection_args: Option<&[Option<Vec<u16>>]>,
        sort_order: Option<&str>) -> Option<Self> {
        if selection.is_none() && selection_args.is_none() && sort_order.is_none() {
            return None;
        }
        let mut values = BTreeMap::new();
        if let Some(value) = selection {
            values.insert("android:query-arg-sql-selection".into(), ContentValue::String(value.into()));
        }
        if let Some(value) = selection_args {
            values.insert("android:query-arg-sql-selection-args".into(), ContentValue::StringArray(value.to_vec()));
        }
        if let Some(value) = sort_order {
            values.insert("android:query-arg-sql-sort-order".into(), ContentValue::String(value.into()));
        }
        Some(Self(values))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContentQuery {
    pub uri: ContentUri,
    pub projection: Option<Vec<String>>,
    pub arguments: Option<ContentArguments>,
}

/// The actual SQL query inputs consumed by the public Cursor query overload. Nullable
/// arrays/elements and UTF-16 are preserved; this is not a materialized result carrier.
#[cfg(target_os = "android")]
#[derive(Clone)]
pub struct ContentCursorQuery {
    /// The same owner-issued Uri; routing never replaces this class identity.
    pub uri: native_uri_abi::UriReference,
    pub projection: Option<Vec<Option<Vec<u16>>>>,
    pub selection: Option<Vec<u16>>,
    pub selection_args: Option<Vec<Option<Vec<u16>>>>,
    pub sort_order: Option<Vec<u16>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContentQueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<ContentValue>>,
    /// Owner generation at the provider transaction cut; consumers must not invent one.
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MutationKind {
    Insert,
    Update,
    Delete,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContentMutation {
    pub kind: MutationKind,
    pub uri: ContentUri,
    pub values: ContentValues,
    pub arguments: Option<ContentArguments>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentMutationResult {
    pub affected_rows: i32,
    pub inserted_uri: Option<ContentUri>,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContentCall {
    pub authority: String,
    pub method: String,
    pub argument: Option<String>,
    pub extras: Option<ContentArguments>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContentCallResult {
    pub values: Option<ContentArguments>,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProviderReference {
    Stable,
    Unstable,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ProviderKey {
    pub authority: String,
    pub user_id: i32,
}
