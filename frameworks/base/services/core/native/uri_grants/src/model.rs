// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use native_framework::native_content_runtime::{ContentError, ContentUri};
use native_framework::native_intent::DataPattern;
use std::collections::BTreeSet;
use std::fmt;

pub const USER_ALL: i32 = -1;
pub const USER_CURRENT: i32 = -2;
pub const USER_NULL: i32 = -10_000;
pub const PER_USER_RANGE: u32 = 100_000;
pub const ROOT_UID: u32 = 0;
pub const SYSTEM_UID: u32 = 1_000;

pub const FLAG_GRANT_READ_URI_PERMISSION: u32 = 0x0000_0001;
pub const FLAG_GRANT_WRITE_URI_PERMISSION: u32 = 0x0000_0002;
pub const FLAG_GRANT_PERSISTABLE_URI_PERMISSION: u32 = 0x0000_0040;
pub const FLAG_GRANT_PREFIX_URI_PERMISSION: u32 = 0x0000_0080;
pub const ACCESS_MODE_FLAGS: u32 = FLAG_GRANT_READ_URI_PERMISSION | FLAG_GRANT_WRITE_URI_PERMISSION;
pub const URI_GRANT_MODE_FLAGS: u32 =
    ACCESS_MODE_FLAGS | FLAG_GRANT_PERSISTABLE_URI_PERMISSION | FLAG_GRANT_PREFIX_URI_PERMISSION;

pub const STRENGTH_NONE: u8 = 0;
pub const STRENGTH_OWNED: u8 = 1;
pub const STRENGTH_GLOBAL: u8 = 2;
pub const STRENGTH_PERSISTABLE: u8 = 3;
pub const INVALID_TIME_MILLIS: i64 = i64::MIN;
pub const MAX_PERSISTED_URI_GRANTS: usize = 512;

pub fn user_id(uid: u32) -> i32 {
    (uid / PER_USER_RANGE) as i32
}

pub fn app_id(uid: u32) -> u32 {
    uid % PER_USER_RANGE
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct GrantUri {
    pub source_user_id: i32,
    pub uri: ContentUri,
    pub prefix: bool,
}

impl GrantUri {
    pub fn new(
        source_user_id: i32,
        uri: ContentUri,
        mode_flags: u32,
    ) -> Result<Self, UriGrantError> {
        let stripped = uri.without_user_id().map_err(UriGrantError::from)?;
        if source_user_id < 0 || stripped.encoded() != uri.encoded() {
            return Err(UriGrantError::IllegalArgument(
                "GrantUri requires a concrete source user and a URI without embedded user"
                    .to_owned(),
            ));
        }
        Ok(Self {
            source_user_id,
            uri,
            prefix: mode_flags & FLAG_GRANT_PREFIX_URI_PERMISSION != 0,
        })
    }

    /// Mirrors `GrantUri.resolve`: an embedded `user@authority` wins over the intent hint and is
    /// removed from the canonical URI used as the state key.
    pub fn resolve(
        default_source_user_id: i32,
        uri: ContentUri,
        mode_flags: u32,
    ) -> Result<Self, UriGrantError> {
        let source_user_id = uri.user_id_or(default_source_user_id);
        if source_user_id < 0 {
            return Err(UriGrantError::IllegalArgument(format!(
                "invalid URI source user {source_user_id}"
            )));
        }
        let uri = uri.without_user_id().map_err(UriGrantError::from)?;
        Self::new(source_user_id, uri, mode_flags)
    }

    pub fn matches_path_prefix(&self, requested: &GrantUri) -> bool {
        self.source_user_id == requested.source_user_id
            && self.uri.authority() == requested.uri.authority()
            && path_is_prefix(self.uri.path_segments(), requested.uri.path_segments())
    }
}

fn path_is_prefix(prefix: &[String], value: &[String]) -> bool {
    prefix.len() <= value.len() && prefix.iter().zip(value).all(|(left, right)| left == right)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderPathPermission {
    pub pattern: DataPattern,
    pub read_permission: Option<String>,
    pub write_permission: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UriGrantProviderFacts {
    pub package_generation: u64,
    pub package_name: String,
    pub class_name: String,
    pub authorities: Vec<String>,
    pub uid: u32,
    pub exported: bool,
    pub read_permission: Option<String>,
    pub write_permission: Option<String>,
    pub path_permissions: Vec<ProviderPathPermission>,
    pub grant_uri_permissions: bool,
    pub force_uri_permissions: bool,
    pub uri_permission_patterns: Vec<DataPattern>,
}

impl UriGrantProviderFacts {
    pub fn validate(&self, authority: &str, source_user_id: i32) -> Result<(), UriGrantError> {
        if self.package_generation == 0
            || self.package_name.is_empty()
            || self.class_name.is_empty()
            || !self
                .authorities
                .iter()
                .any(|candidate| candidate == authority)
            || user_id(self.uid) != source_user_id
            || self
                .authorities
                .iter()
                .any(|candidate| candidate.is_empty() || candidate.as_bytes().contains(&0))
        {
            return Err(UriGrantError::Unavailable(
                "Package returned inconsistent provider grant facts".to_owned(),
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GrantClipItem {
    Uri(ContentUri),
    Intent(Box<GrantIntent>),
    Neither,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GrantIntent {
    pub mode_flags: u32,
    pub content_user_hint: i32,
    pub data: Option<ContentUri>,
    pub clip_items: Vec<GrantClipItem>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NeededUriGrants {
    pub target_package: String,
    pub target_uid: u32,
    pub mode_flags: u32,
    pub uris: BTreeSet<GrantUri>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct UriPermissionOwnerHandle {
    pub token_identity: u64,
    pub generation: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PersistedUriGrant {
    pub source_user_id: i32,
    pub target_user_id: i32,
    pub source_package: String,
    pub target_package: String,
    pub uri: ContentUri,
    pub prefix: bool,
    pub mode_flags: u32,
    pub created_time_millis: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UriPermissionSnapshot {
    pub source_package: String,
    pub target_package: String,
    pub target_uid: u32,
    pub uri: GrantUri,
    pub mode_flags: u32,
    pub persisted_mode_flags: u32,
    pub persisted_create_time_millis: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UriGrantError {
    IllegalArgument(String),
    Security(String),
    Unavailable(String),
    Persistence(String),
    OwnerDead,
}

impl fmt::Display for UriGrantError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IllegalArgument(message) => write!(formatter, "illegal argument: {message}"),
            Self::Security(message) => write!(formatter, "security: {message}"),
            Self::Unavailable(message) => write!(formatter, "unavailable: {message}"),
            Self::Persistence(message) => write!(formatter, "persistence: {message}"),
            Self::OwnerDead => formatter.write_str("URI permission owner is dead"),
        }
    }
}

impl std::error::Error for UriGrantError {}

impl From<ContentError> for UriGrantError {
    fn from(error: ContentError) -> Self {
        Self::IllegalArgument(error.to_string())
    }
}
