// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! View and TextView search for AccessibilityInteractionController's real host nodes.
use super::{ViewBinding, ViewObject, ViewReference};
use crate::native_accessibility_node_info::AccessibilityNode;
use native_handler_runtime::CallbackFailure;
use std::{ffi::{c_char, CString}, sync::Arc};

type Result<T> = std::result::Result<T, CallbackFailure>;
const ACCESSIBILITY_TOOL: i32 = 0x200;

impl ViewReference {
    pub(crate) unsafe fn append_accessibility_nodes_by_id(
        &self, name: &[u16], flags: i32, nodes: &mut Vec<AccessibilityNode>,
    ) -> Result<()> {
        let context = self.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = unsafe { context.view_resources()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let id = crate::native_system_resources::resource_identifier(&resources, name)? as i32;
        if id <= 0 { return Ok(()); }
        visit_hierarchy(&self.allocation()?, false, &mut |owner| {
            let view = owner.inherited_view();
            if view.id() == id && is_search_result_view(&view, flags)? {
                let reference = ViewBinding::from_allocation(owner).rooted()?;
                nodes.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                nodes.push(unsafe { reference.accessibility_node()? });
            }
            Ok(())
        })
    }

    pub(crate) unsafe fn accessibility_nodes_by_text(&self, query: &[u16], flags: i32)
        -> Result<Option<Vec<AccessibilityNode>>> {
        if query.is_empty() || !is_shown(self.view())? { return Ok(None); }
        let locale = native_locale_client::LocaleValue::default_value().map_err(CallbackFailure::new)?;
        let tag = locale.language_tag().map_err(|error| CallbackFailure::new(std::io::Error::other(error)))?;
        let locale = CString::new(tag).map_err(CallbackFailure::new)?;
        let needle = lower_case(query, &locale)?;
        let matches = |value: &[u16]| -> Result<bool> {
            Ok(lower_case(value, &locale)?.windows(needle.len()).any(|part| part == needle.as_slice()))
        };
        let mut found = Vec::new();
        visit_hierarchy(&self.allocation()?, true, &mut |owner| {
            let view = owner.inherited_view();
            let description = view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .content_description.clone();
            let by_description = description.map(|value| matches(&value.text().to_utf16()?))
                .transpose()?.unwrap_or(false);
            let matched = if by_description {
                true
            } else if let Some(text) = owner.text_view_superclass() {
                matches(&text.text_view_owner().text()?.text().to_utf16()?)?
            } else { false };
            if matched {
                found.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                found.push(ViewBinding::from_allocation(owner).rooted()?);
            }
            Ok(())
        })?;
        if found.is_empty() { return Ok(None); }
        let mut nodes = Vec::new();
        nodes.try_reserve_exact(found.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for reference in found {
            if is_search_result_view(reference.view(), flags)? {
                nodes.push(unsafe { reference.accessibility_node()? });
            }
        }
        Ok(Some(nodes))
    }
}

fn is_shown(view: &super::View) -> Result<bool> {
    Ok(view.window_visibility()? == 0 && view.is_shown()?)
}

fn is_search_result_view(view: &super::View, flags: i32) -> Result<bool> {
    Ok(is_shown(view)? && (flags & ACCESSIBILITY_TOOL != 0 || !view.is_accessibility_data_sensitive()))
}

/// Both searches follow ViewGroup's actual child order and root namespaces.
/// The predicate walk also visits ListView's fixed rows through its override.
fn visit_hierarchy(owner: &Arc<dyn ViewObject>, text_search: bool,
    visit: &mut impl FnMut(&Arc<dyn ViewObject>) -> Result<()>,
) -> Result<()> {
    visit(owner)?;
    if let Some(group) = owner.inherited_group() {
        let (slots, count) = group.rooted_child_array()?;
        for index in 0..count {
            slots.with_child(index, |child| {
                let view = child.inherited_view();
                if view.is_root_namespace() || (text_search && view.visibility() != 0) { return Ok(()); }
                visit_hierarchy(child, text_search, visit)
            })?;
        }
    }
    if !text_search {
        if let Some(list) = owner.list_view_superclass() {
            list.find_in_fixed_rows(None, |row| {
                visit_hierarchy(&row.allocation()?, text_search, visit)?;
                Ok(None::<()>)
            })?;
        }
    }
    Ok(())
}

/// String.toLowerCase uses the current default locale and leaves UTF-16 intact,
/// including supplementary characters and isolated surrogates.
fn lower_case(value: &[u16], locale: &std::ffi::CStr) -> Result<Vec<u16>> {
    extern "C" {
        fn u_strToLower(destination: *mut u16, capacity: i32, source: *const u16,
            length: i32, locale: *const c_char, status: *mut i32) -> i32;
    }
    if value.is_empty() { return Ok(Vec::new()); }
    let length = i32::try_from(value.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    let mut output = Vec::new();
    let mut capacity = length;
    loop {
        output.try_reserve_exact(capacity as usize - output.len())
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        output.resize(capacity as usize, 0);
        let mut status = 0;
        // SAFETY: Both slices and the terminated locale outlive ICU; the output
        // is separately owned with capacity for the supplied UTF-16 length.
        let written = unsafe { u_strToLower(output.as_mut_ptr(), capacity, value.as_ptr(),
            length, locale.as_ptr(), &mut status) };
        if status == 15 && written > capacity {
            capacity = written;
            continue;
        }
        if status > 0 || written < 0 || written > capacity {
            return Err(CallbackFailure::new(std::io::Error::other(
                format!("ICU lowercase failed with UErrorCode {status}"))));
        }
        output.truncate(written as usize);
        return Ok(output);
    }
}
