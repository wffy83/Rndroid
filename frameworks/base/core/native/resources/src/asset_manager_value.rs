// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original AssetManager's final private TypedValue mValue. This is only
//! its language field storage: no lookup/cache/policy or per-image singleton.
use std::sync::{Arc, Mutex};
use std::any::Any;

/// The original already-written native TypedValue fields. Its string field
/// retains the allocating text owner's own capture; only that owner reads it.
#[derive(Clone)]
pub struct AssetManagerValueFields {
    /// Original TypedValue.type.
    pub data_type: i32,
    /// Original value data.
    pub data: i32,
    /// Java's original cookie, native cookie +1.
    pub asset_cookie: i32,
    /// Original resolved resource ID.
    pub resource_id: i32,
    /// Converted ActivityInfo configuration bits, after native CopyValue.
    pub changing_configurations: i32,
    /// Original selected density.
    pub density: i32,
    /// Same original nullable CharSequence field, not String contents/identity.
    pub string: Option<Arc<dyn Any + Send + Sync>>,
}
impl Default for AssetManagerValueFields {
    fn default() -> Self {
        Self { data_type: 0, data: 0, asset_cookie: 0, resource_id: 0,
            changing_configurations: -1, density: 0, string: None }
    }
}
/// One actual AssetManager.mValue; clones borrow that SAME instance's fields.
/// SystemAssets and each new package manager create their own original value.
#[derive(Default, Clone)]
pub struct AssetManagerValue(Arc<Mutex<AssetManagerValueFields>>);
impl std::fmt::Debug for AssetManagerValue {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("AssetManager.mValue")
    }
}
impl AssetManagerValue {
    /// Short original fields access. No virtual text/resources/span calls,
    /// root acquisition or same-field reentrancy occurs while this guard lives.
    /// # Safety
    /// The caller honors those short-field/nonreentrancy conditions and retires
    /// replaced foreign roots after this guard has returned.
    pub unsafe fn with_fields<R>(&self, operation: impl FnOnce(&mut AssetManagerValueFields) -> R) -> R {
        let mut fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        operation(&mut fields)
    }
}
