// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/provider/SearchIndexablesProvider.java
// Copyright (C) 2014 The Android Open Source Project

//! Original SearchIndexablesProvider's bind-time attachInfo prefix. The existing
//! ContentProvider superclass and Transport remain the same Framework allocation;
//! indexing request bodies are not implemented by this startup-only owner leaf.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_uri::UriMatcher;
use std::sync::Mutex;

#[derive(Default)]
struct State { authority: Option<Vec<u16>>, matcher: Option<UriMatcher> }

/// Per-original-Provider mAuthority/mMatcher, never a process-wide indexing registry.
pub struct SearchIndexablesProvider { state: Mutex<State> }
impl Default for SearchIndexablesProvider {
    fn default() -> Self { Self::new() }
}
impl SearchIndexablesProvider {
    /// Constructor defaults are null; Matcher allocation belongs to attachInfo.
    pub fn new() -> Self { Self { state: Mutex::new(State::default()) } }

    /// Executes the original assignments/addURI calls before the three validity
    /// checks. Failure preserves the already-written authority and Matcher tree;
    /// the caller then runs the SAME ContentProvider.attachInfo only on success.
    pub fn attach_info(&self, authority: Option<&[u16]>, exported: bool,
        grant_uri_permissions: bool, read_permission: Option<&str>) -> Result<(), CallbackFailure> {
        {
            let mut state = self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            state.authority = authority.map(<[u16]>::to_vec);
            state.matcher = Some(UriMatcher::new(-1));
            let State { authority, matcher } = &mut *state;
            let matcher = matcher.as_mut().expect("same just-assigned mMatcher");
            for (path, code) in [("settings/indexables_xml_res", 1), ("settings/indexables_raw", 2),
                ("settings/non_indexables_key", 3), ("settings/site_map_pairs", 4),
                ("settings/slice_uri_pairs", 5), ("settings/dynamic_indexables_raw", 6)] {
                matcher.add_uri(authority.as_deref(), Some(&path.to_utf16_vec()), code)?;
            }
        }
        if !exported { return Err(security("Provider must be exported")); }
        if !grant_uri_permissions { return Err(security("Provider must grantUriPermissions")); }
        if read_permission != Some("android.permission.READ_SEARCH_INDEXABLES") {
            return Err(security("Provider must be protected by READ_SEARCH_INDEXABLES"));
        }
        Ok(())
    }
}
fn security(message: &str) -> CallbackFailure {
    native_throwable_sdk::security_message(Some(&message.to_utf16_vec()))
}
