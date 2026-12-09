// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/AttributionSource.java
// Copyright (C) 2021 The Android Open Source Project

//! Actual AttributionSourceState allocation and the selected original diagnostics.
//!
//! Fields belong to this one original object. Next links retain those same objects;
//! only a real Parcel/wire projection copies their fields. Identity is process-local,
//! assigned once per allocation, never a wire value, pointer string or registry key.
use framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState;
use std::sync::{Arc, Weak};

/// Same original State object, shared by local callers and AttributionSource wrappers.
#[derive(Debug)]
pub struct StateObject {
    /// Original accessing process, including PID_UNKNOWN.
    pub pid: i32,
    /// Original Android UID.
    pub uid: i32,
    /// Nullable original package name.
    pub package_name: Option<String>,
    /// Nullable original attribution tag.
    pub attribution_tag: Option<String>,
    /// Same original Binder token.
    pub token: Option<binder::SpIBinder>,
    /// Original nullable array and nullable String elements.
    pub renounced_permissions: Option<Vec<Option<String>>>,
    /// Original array of object references, not recursively copied local States.
    pub next: Vec<Arc<StateObject>>,
    identity_hash: i32,
    // Constructor-issued inward identity; an asynchronous consumer retains this
    // actual State rather than reconstructing it from its Parcelable fields.
    self_reference: Weak<Self>,
}
impl StateObject {
    /// Original new State; next elements retain their same original allocations.
    pub fn new(pid: i32, uid: i32, package_name: Option<String>,
        attribution_tag: Option<String>, token: Option<binder::SpIBinder>,
        renounced_permissions: Option<Vec<Option<String>>>, next: Vec<Arc<Self>>) -> Arc<Self> {
        extern "C" { fn arc4random() -> u32; }
        let identity_hash = loop {
            let value = (unsafe { arc4random() } & 0x7fff_ffff) as i32;
            if value != 0 { break value; }
        };
        Arc::new_cyclic(|this| Self { pid, uid, package_name, attribution_tag, token,
            renounced_permissions, next, identity_hash, self_reference: this.clone() })
    }
    /// Retains this constructor-issued State allocation for an escaping original consumer.
    pub fn retained(&self) -> Option<Arc<Self>> { self.self_reference.upgrade() }
    /// Actual remote Parcel construction creates fresh State objects at every link.
    /// This consumes the decoded fields; no local alias is recovered by comparing values.
    pub fn from_wire(source: AttributionSourceState) -> Arc<Self> {
        Self::new(source.pid, source.uid, source.packageName, source.attributionTag,
            source.token, source.renouncedPermissions,
            source.next.into_iter().map(Self::from_wire).collect())
    }
    /// Original Parcelable fields only. Process-local identity is never serialized.
    pub fn to_wire(&self) -> AttributionSourceState {
        AttributionSourceState { pid: self.pid, uid: self.uid,
            packageName: self.package_name.clone(), attributionTag: self.attribution_tag.clone(),
            token: self.token.clone(), renouncedPermissions: self.renounced_permissions.clone(),
            next: self.next.iter().map(|next| next.to_wire()).collect() }
    }
    /// Original AttributionSource(current,next): new parent State, same supplied child.
    pub fn with_next(current: &Self, next: Option<&Arc<Self>>) -> Arc<Self> {
        Self::new(current.pid, current.uid, current.package_name.clone(),
            current.attribution_tag.clone(), current.token.clone(),
            current.renounced_permissions.clone(), next.cloned().into_iter().collect())
    }
    /// A real derived Context constructor copies its scalar fields but retains
    /// the original token, renounced values and SAME next objects.
    pub fn for_context(current: &Self, pid: i32, uid: i32,
        package_name: Option<String>, attribution_tag: Option<String>) -> Arc<Self> {
        Self::new(pid, uid, package_name, attribution_tag, current.token.clone(),
            current.renounced_permissions.clone(), current.next.clone())
    }
    /// Stable Object.hashCode of this actual State allocation, shared by Arc aliases.
    pub fn identity_hash_code(&self) -> i32 { self.identity_hash }

}
