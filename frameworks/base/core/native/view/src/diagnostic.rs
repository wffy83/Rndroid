// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View parent assignment and the diagnostic of a rejected second parent.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{resource_failure, View, ViewParent};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

impl View {
    /// All aliases of the original View share this lazy CoreOj identity hash.
    pub(crate) fn object_identity_hash_code(&self) -> i32 {
        native_core_oj::native_java_lang_object::identity_hash_code(&self.identity_hash)
    }
    // Only the actual last Group owner calls this. An independently retained
    // child becomes unparented when its unmounted hierarchy ends; arbitrary
    // failed Weak upgrades, live reparenting and attached Views are not covered.
    pub(super) fn retire_unmounted_parent(&self, parent_identity: usize) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.attach_info.is_none() && fields.parent.as_ref().map_or(false,
            |parent| parent.as_ptr() as *const () as usize == parent_identity) {
            fields.parent = None;
        }
    }
    pub(super) fn get_autofill_view_id(&self) -> Result<i32, CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).autofill_view_id == -1 {
            let context = self.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let value = context.next_autofill_id()?;
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).autofill_view_id = value;
        }
        Ok(self.fields.lock().unwrap_or_else(|e| e.into_inner()).autofill_view_id)
    }
    /// Original lazy getAutofillId/getAutofillViewId, including the Context's
    /// virtual allocator even when EditorInfo later clears a disconnected id.
    pub fn get_autofill_id(&self) -> Result<Arc<crate::native_autofill_id::AutofillId>, CallbackFailure> {
        let current = self.fields.lock().unwrap_or_else(|e| e.into_inner()).autofill_id.clone();
        if current.is_none() {
            let value = self.get_autofill_view_id()?;
            let previous = self.fields.lock().unwrap_or_else(|e| e.into_inner()).autofill_id
                .replace(Arc::new(crate::native_autofill_id::AutofillId::new(value)));
            drop(previous);
        }
        Ok(self.fields.lock().unwrap_or_else(|e| e.into_inner()).autofill_id.clone()
            .expect("normal getAutofillId publishes the same field"))
    }
    /// Original assignParent null/replace guards. A live non-null inward link is
    /// still non-null even when its producer's lifetime contract was violated;
    /// no upgrade failure may silently authorize a second parent.
    /// # Safety
    /// Same main hierarchy/component/image is rooted through any virtual diagnostic.
    pub unsafe fn assign_parent(&self, parent: Option<&Arc<dyn ViewParent>>)
        -> Result<(), CallbackFailure> {
        let allowed = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .parent.is_none() || parent.is_none();
        if allowed {
            return self.replace_parent_field(parent);
        }
        // Original String concatenation invokes this actual class's toString.
        // No parent/field lock is held through the diagnostic or its failure.
        let allocation = self.allocation.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let diagnostic = match allocation {
            Some(allocation) => allocation.upgrade()
                .ok_or_else(|| CallbackFailure::new(super::ReleasedViewAllocation))?
                .to_string_utf16()?,
            None if self.class_name.as_slice() == crate::native_view::declaration_name!("android.view.View") =>
                self.to_string_super(|| Ok(self.id()))?,
            None => return Err(CallbackFailure::new(super::ReleasedViewAllocation)),
        };
        let mut message: Vec<u16> = "view ".to_utf16_vec();
        message.extend(diagnostic);
        message.extend(" being added, but it already has a parent".encode_utf16());
        Err(native_throwable_sdk::runtime_exception_message(Some(&message)))
    }

    // Raw original mParent store shared with ViewGroup.add/remove (those sites
    // do not invoke assignParent's second-parent diagnostic). The field is the
    // only representation: readers upgrade it under the same lock and pin the
    // actual parent themselves; the replaced link is dropped outside the lock.
    pub(super) fn replace_parent_field(&self, parent: Option<&Arc<dyn ViewParent>>)
        -> Result<(), CallbackFailure> {
        let old = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).parent, parent.map(Arc::downgrade));
        drop(old);
        Ok(())
    }

    /// Same original assignParent store at Root.setView, with the real Root's
    /// WMG publication/clear dominance distinguished from an escaped Root capture.
    /// # Safety
    /// Only the actual ViewRoot.setView caller may pass a non-null parent here,
    /// after WMG has published that same Root. Its table/queued root covers the
    /// complete current link until the original clear; no arbitrary ViewParent
    /// or independently stored RootBackedge satisfies this contract.
    pub unsafe fn assign_window_root_parent(&self, parent: &Arc<dyn ViewParent>,
        root: &crate::native_view_root_impl::ViewRootPin) -> Result<(), CallbackFailure> {
        assert_eq!(parent.source_allocation_identity(), root.allocation_identity(),
            "Root.setView supplies two facets of the same actual Root");
        let allowed = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .parent.is_none();
        if !allowed {
            return self.assign_parent(Some(parent));
        }
        self.replace_parent_field(Some(parent))
    }

    pub(super) unsafe fn to_string_super(&self, get_id: impl FnOnce() -> Result<i32, CallbackFailure>)
        -> Result<Vec<u16>, CallbackFailure> {
        let mut out = self.class_name.clone();
        out.push(u16::from(b'{'));
        out.extend(format!("{:x} ", self.object_identity_hash_code() as u32).encode_utf16());
        let (flags, private, bounds) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.view_flags, fields.private_flags, fields.bounds)
        };
        out.push(u16::from(match flags & 0x0c { 0 => b'V', 4 => b'I', 8 => b'G', _ => b'.' }));
        for (mask, expected, yes) in [
            (1, 1, b'F'), (0x20, 0, b'E'), (0x80, 0, b'D'),
            (0x100, 0x100, b'H'), (0x200, 0x200, b'V'),
            (0x4000, 0x4000, b'C'), (0x20_0000, 0x20_0000, b'L'),
            (0x80_0000, 0x80_0000, b'X'),
        ] { out.push(u16::from(if flags & mask == expected { yes } else { b'.' })); }
        out.push(u16::from(b' '));
        for (mask, yes) in [(8, b'R'), (2, b'F'), (4, b'S')] {
            out.push(u16::from(if private & mask != 0 { yes } else { b'.' }));
        }
        out.push(u16::from(if private & 0x0200_0000 != 0 { b'p' }
            else if private & 0x4000 != 0 { b'P' } else { b'.' }));
        for (mask, yes) in [(0x1000_0000, b'H'), (0x4000_0000, b'A'),
            (i32::MIN, b'I'), (0x0020_0000, b'D')] {
            out.push(u16::from(if private & mask != 0 { yes } else { b'.' }));
        }
        out.extend(format!(" {},{}-{},{}", bounds[0], bounds[1], bounds[2], bounds[3]).encode_utf16());
        self.append_id(&mut out, get_id)?;
        let autofill_id = self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).autofill_id.clone();
        if let Some(autofill_id) = autofill_id {
            out.extend(" aid=".encode_utf16());
            out.extend(autofill_id.to_utf16());
        }
        out.push(u16::from(b'}'));
        Ok(out)
    }

    pub(super) unsafe fn append_id(&self, out: &mut Vec<u16>,
        get_id: impl FnOnce() -> Result<i32, CallbackFailure>) -> Result<(), CallbackFailure> {
        let id = get_id()?;
        if id == -1 { return Ok(()); }
        out.extend(format!(" #{:x}", id as u32).encode_utf16());
        // Original mResources member, read after the virtual getId call. Each
        // name getter below reselects this same Resources' current Impl itself.
        let resources = self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).resources.clone();
        if id <= 0 || (id as u32) >> 24 == 0 { return Ok(()); }
        let Some(resources) = resources else { return Ok(()); };
        let names = (|| {
            let package = match (id as u32) & 0xff00_0000 {
                0x7f00_0000 => "app".to_utf16_vec(),
                0x0100_0000 => "android".to_utf16_vec(),
                _ => crate::native_system_resources::reference_resource_package_name(
                    resources.borrowed_handle(), id as u32)?,
            };
            let kind = crate::native_system_resources::reference_resource_type_name(
                resources.borrowed_handle(), id as u32)?;
            let entry = crate::native_system_resources::reference_resource_entry_name(
                resources.borrowed_handle(), id as u32)?;
            Ok::<_, native_resources_read_abi::ResourceReadError>((package, kind, entry))
        })();
        match names {
            Ok((package, kind, entry)) => {
                out.push(u16::from(b' '));
                out.extend(package);
                out.push(u16::from(b':'));
                out.extend(kind);
                out.push(u16::from(b'/'));
                out.extend(entry);
                Ok(())
            }
            Err(error) if error.not_found => Ok(()),
            Err(error) => Err(resource_failure(error)),
        }
    }

    /// Original View.setAutofillId's existing-ID writer used by the diagnostic.
    /// It does not allocate a manager, an ID sequence or a lazy autofill ID.
    pub fn set_autofill_id(&self, id: Option<Arc<crate::native_autofill_id::AutofillId>>)
        -> Result<(), CallbackFailure> {
        if crate::native_log_output::is_loggable("View.Autofill", 2) {
            let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .autofill_id.clone();
            let mut message: Vec<u16> = "setAutofill(): from ".to_utf16_vec();
            append_nullable_id(&mut message, old.as_deref());
            message.extend(" to ".encode_utf16());
            append_nullable_id(&mut message, id.as_deref());
            crate::native_log_output::record_utf16(0, 2,
                &"View.Autofill".to_utf16_vec(), &message);
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).attach_info.is_some() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Cannot set autofill id when view is attached".to_utf16_vec())));
        }
        if id.as_ref().map_or(false, |id| !id.is_non_virtual()) {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Cannot set autofill id assigned to virtual views".to_utf16_vec())));
        }
        let previous = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if id.is_none() && fields.private_flags3 & 0x4000_0000 == 0 { return Ok(()); }
            let previous = std::mem::replace(&mut fields.autofill_id, id);
            if let Some(id) = &fields.autofill_id {
                fields.autofill_view_id = id.view_id();
                fields.private_flags3 |= 0x4000_0000;
            } else {
                fields.autofill_view_id = -1;
                fields.private_flags3 &= !0x4000_0000;
            }
            previous
        };
        drop(previous);
        Ok(())
    }
}
fn append_nullable_id(out: &mut Vec<u16>, id: Option<&crate::native_autofill_id::AutofillId>) {
    match id {
        Some(id) => out.extend(id.to_utf16()),
        None => out.extend("null".encode_utf16()),
    }
}
