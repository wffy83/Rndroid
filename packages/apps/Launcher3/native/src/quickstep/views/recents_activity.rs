// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Base/StatefulActivity fields needed by pooled cold constructors.
//! Launcher implements this on its resident same-object facet. It must never
//! own/borrow a MAIN Rc on the ViewPool constructor thread or cache DP scalars.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use native_view_client::ConstructorContext;
use std::sync::Arc;

pub trait RecentsActivity: Send + Sync {
    fn allocation_identity(&self) -> usize;
    /// Same original Activity's resident dynamic field graph, as issued with
    /// its Activity constructor. This is an inward edge, not an outward root.
    fn activity_field_source(&self) -> &Reference;
    fn application_context(&self) -> InwardApplicationContext;
    /// Original activity.getSystemService(LauncherApps.class), on this caller.
    fn launcher_apps(&self) -> Result<Option<native_context_sdk::LauncherApps>, CallbackFailure>;
    /// Re-read this same original getDeviceProfile() field on every call.
    fn overview_task_thumbnail_top_margin_px(&self) -> Result<i32, CallbackFailure>;
}

/// BaseActivity.fromContext's actual ContextWrapper walk, preserving the
/// constructor Context's identity instead of substituting a captured Launcher.
pub fn from_context(
    context: &ConstructorContext,
    expected: &Arc<dyn RecentsActivity>,
) -> Result<Arc<dyn RecentsActivity>, CallbackFailure> {
    let class = context.declaring_class()?;
    if class.name
        == "com.android.launcher3.Launcher"
            .to_utf16_vec()
        || class.name
            == "com.android.launcher3.uioverrides.QuickstepLauncher"
                .to_utf16_vec()
    {
        let original = class.component.ok_or_else(|| {
            crate::boundary("BaseActivity declaration lost its original Activity source")
        })?;
        if original.allocation_identity() != expected.allocation_identity() {
            return Err(crate::boundary(
                "BaseActivity.fromContext resolved another original Activity",
            ));
        }
        return Ok(expected.clone());
    }
    if class.is_wrapper {
        if let Some(base) = context.base_context()? {
            return from_context(&base, expected);
        }
        // The recursive Java call with a null base reaches the final IAE.
    }
    Err(native_throwable_sdk::illegal_argument_message(Some(
        &"Cannot find BaseActivity in parent tree"
            .to_utf16_vec(),
    )))
}
