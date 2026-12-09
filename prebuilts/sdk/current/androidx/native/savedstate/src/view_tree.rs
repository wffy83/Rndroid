// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ViewTreeSavedStateRegistryOwner.set: the View's existing keyed tag
//! owns the SAME owner object and its dynamic Fields. No second owner cache.
use native_androidx_lifecycle_engine::view_tree::OwnerTag;
use native_handler_runtime::CallbackFailure;
use native_view_client::View;

/// Sets or clears the actual SavedState keyed tag. The caller supplies the
/// merged AAPT id, not the Lifecycle key; both tags may retain the same facet
/// over the same concrete owner allocation. This method adds no tag authority.
pub fn set(view: &View, key: i32, owner: Option<&OwnerTag>)
    -> Result<(), CallbackFailure> {
    native_androidx_lifecycle_engine::view_tree::set(view, key, owner)
}
