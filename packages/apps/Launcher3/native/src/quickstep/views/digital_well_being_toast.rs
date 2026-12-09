// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DigitalWellBeingToast cold constructor. No usage query, banner,
//! observer or handler is created until the original bind path asks for one.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::recents_activity::RecentsActivity;
use native_handler_runtime::CallbackFailure;
use native_view_client::{ViewMember, ViewWeak};
use std::sync::Arc;

/// Original class initialization, kept lazy until the first `new` expression.
/// All instances share this SAME Framework Intent, not per-Task copies.
pub struct DigitalWellBeingClassFields {
    open_app_usage_settings:
        once_cell::sync::OnceCell<Result<native_intent_sdk::Intent, CallbackFailure>>,
}
impl DigitalWellBeingClassFields {
    pub fn new() -> Self {
        Self {
            open_app_usage_settings: once_cell::sync::OnceCell::new(),
        }
    }
    fn initialize(&self) -> Result<(), CallbackFailure> {
        self.open_app_usage_settings
            .get_or_init(|| {
                native_intent_sdk::Intent::new_action(Some(
                    &"android.settings.action.APP_USAGE_SETTINGS"
                        .to_utf16_vec(),
                ))
            })
            .as_ref()
            .map(|_| ())
            .map_err(Clone::clone)
    }
}

pub struct DigitalWellBeingToast {
    _activity: Arc<dyn RecentsActivity>,
    _task_view: ViewWeak,
    _launcher_apps: Option<native_context_sdk::LauncherApps>,
    banner: Option<ViewMember>,
    pub has_limit: bool,
    pub app_usage_limit_time_ms: i64,
    pub app_remaining_time_ms: i64,
    banner_offset_percentage: std::cell::Cell<f32>,
    pub split_banner_config: i32,
    pub split_offset_translation_y: f32,
    pub split_offset_translation_x: f32,
}
impl DigitalWellBeingToast {
    pub fn new(
        activity: Arc<dyn RecentsActivity>,
        task_view: ViewWeak,
    ) -> Result<Self, CallbackFailure> {
        crate::image::class_fields()?
            .digital_well_being_fields
            .initialize()?;
        // Preserve this caller-thread service lookup after mActivity and
        // mTaskView have acquired their original same-object relationships.
        let launcher_apps = activity.launcher_apps()?;
        Ok(Self {
            _activity: activity,
            _task_view: task_view,
            _launcher_apps: launcher_apps,
            banner: None,
            has_limit: false,
            app_usage_limit_time_ms: 0,
            app_remaining_time_ms: 0,
            banner_offset_percentage: std::cell::Cell::new(0.0),
            split_banner_config: 0,
            split_offset_translation_y: 0.0,
            split_offset_translation_x: 0.0,
        })
    }

    pub(super) fn update_banner_offset(&self, percentage: f32)
        -> Result<(), CallbackFailure> {
        let Some(banner) = self.banner.as_ref() else {
            return Ok(());
        };
        if self.banner_offset_percentage.get() == percentage {
            return Ok(());
        }
        self.banner_offset_percentage.set(percentage);
        let view = banner.rooted()?;
        let [_, top, _, bottom] = view.view().bounds()?;
        let translation = (bottom - top) as f32 * percentage + self.split_offset_translation_y;
        view.view().set_translation_y(translation)?;
        view.view().invalidate_outline()
    }
}
