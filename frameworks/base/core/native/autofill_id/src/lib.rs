// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/autofill/AutofillId.java
// Copyright (C) 2017 The Android Open Source Project

//! Original AutofillId value and diagnostic used by View's actual ID member.
//! This is not an AutofillManager/service or a replacement ID allocator.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};
use once_cell::sync::OnceCell;
use std::sync::Arc;
/// The original shared AutofillId.NO_AUTOFILL_ID object, distinct from null.
pub fn no_autofill_id() -> Arc<AutofillId> {
    static VALUE: OnceCell<Arc<AutofillId>> = OnceCell::new();
    VALUE.get_or_init(|| Arc::new(AutofillId::new(0))).clone()
}

/// Original final view/virtual IDs and mutable flags/session on the same object.
pub struct AutofillId {
    view_id: i32,
    flags: AtomicI32,
    virtual_int_id: i32,
    virtual_long_id: i64,
    session_id: AtomicI32,
}
impl AutofillId {
    /// Original AutofillId.equals: identity, then view/int-child/long-child/session.
    /// Flags are deliberately not compared, matching the original value contract.
    pub fn equals(&self, other: Option<&Self>) -> bool {
        let Some(other) = other else { return false; };
        std::ptr::eq(self, other)
            || self.view_id == other.view_id
                && self.virtual_int_id == other.virtual_int_id
                && self.virtual_long_id == other.virtual_long_id
                && self.session_id.load(Relaxed) == other.session_id.load(Relaxed)
    }
    /// Original flags-dependent Parcel field order for this same ID object.
    pub fn write_to_parcel(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        use native_binder_death::proxy::{write_int, write_long};
        let result = (|| {
            write_int(parcel, self.view_id)?;
            write_int(parcel, self.flags.load(Relaxed))?;
            if self.flags.load(Relaxed) & 4 != 0 { write_int(parcel, self.session_id.load(Relaxed))?; }
            if self.flags.load(Relaxed) & 1 != 0 { write_int(parcel, self.virtual_int_id)?; }
            else if self.flags.load(Relaxed) & 2 != 0 { write_long(parcel, self.virtual_long_id)?; }
            Ok(())
        })();
        result.map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    /// Original Parcel constructor, retaining received IDs, flags and session.
    pub fn read_from_parcel(parcel: &binder::binder_impl::BorrowedParcel<'_>) -> Arc<Self> {
        use native_binder_death::proxy::{read_int, read_long};
        let view_id = read_int(parcel);
        let flags = read_int(parcel);
        let session = if flags & 4 != 0 { read_int(parcel) } else { 0 };
        let virtual_id = if flags & 1 != 0 { i64::from(read_int(parcel)) }
            else if flags & 2 != 0 { read_long(parcel) } else { -1 };
        Arc::new(Self::from_fields(flags, view_id, virtual_id, session))
    }
    fn from_fields(flags: i32, view_id: i32, virtual_child_id: i64, session_id: i32) -> Self {
        Self { flags: AtomicI32::new(flags), view_id,
            virtual_int_id: if flags & 1 != 0 { virtual_child_id as i32 } else { -1 },
            virtual_long_id: if flags & 2 != 0 { virtual_child_id } else { -1 },
            session_id: AtomicI32::new(session_id) }
    }
    /// Original AutofillId(int) constructor, without virtual or session flags.
    pub fn new(view_id: i32) -> Self { Self::from_fields(0, view_id, -1, 0) }
    /// Original int virtual-child constructor using the actual host's view ID.
    pub fn virtual_int(host: &Self, virtual_child_id: i32) -> Self {
        Self::virtual_int_from_view_id(host.view_id, virtual_child_id)
    }
    /// Original int-host/int-child overload; no host object is manufactured.
    pub fn virtual_int_from_view_id(host_view_id: i32, virtual_child_id: i32) -> Self {
        Self::from_fields(1, host_view_id, i64::from(virtual_child_id), 0)
    }
    /// Original long virtual-child constructor with its explicit session flag.
    pub fn virtual_long(host: &Self, virtual_child_id: i64, session_id: i32) -> Self {
        Self::from_fields(2 | 4, host.view_id, virtual_child_id, session_id)
    }
    /// Original final getViewId, not View's resource ID or an allocated replacement.
    pub fn view_id(&self) -> i32 { self.view_id }
    /// Original flag query used by View.setAutofillId's virtual-ID rejection.
    pub fn is_non_virtual(&self) -> bool {
        self.flags.load(Relaxed) & 1 == 0 && self.flags.load(Relaxed) & 2 == 0
    }
    /// Original flags assignment precedes the session-ID assignment.
    pub fn set_session_id(&self, session_id: i32) {
        self.flags.store(self.flags.load(Relaxed) | 4, Relaxed);
        self.session_id.store(session_id, Relaxed);
    }
    /// Original reset clears the flag before restoring NO_SESSION.
    pub fn reset_session_id(&self) {
        self.flags.store(self.flags.load(Relaxed) & !4, Relaxed);
        self.session_id.store(0, Relaxed);
    }
    /// Original decimal view[:virtual][@session] format, reading the same live
    /// object's flags at each original query rather than retaining a snapshot.
    pub fn to_utf16(&self) -> Vec<u16> {
        let mut text = self.view_id.to_string();
        if self.flags.load(Relaxed) & 1 != 0 {
            text.push(':');
            text.push_str(&self.virtual_int_id.to_string());
        } else if self.flags.load(Relaxed) & 2 != 0 {
            text.push(':');
            text.push_str(&self.virtual_long_id.to_string());
        }
        if self.flags.load(Relaxed) & 4 != 0 {
            text.push('@');
            text.push_str(&self.session_id.load(Relaxed).to_string());
        }
        text.to_utf16_vec()
    }
}
