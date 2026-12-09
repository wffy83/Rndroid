// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/common/split/SplitDecorManager.java
// Copyright (C) 2021 The Android Open Source Project

//! Original SplitDecorManager superclass/field construction and never-inflated
//! release branch. Positive overlay/ViewHost/animation paths are not supplied.
use native_configuration_client::Configuration;
use native_handler_runtime::CallbackFailure;
use native_iconloader_base_sysui::IconProvider;
use native_surface_control_sdk::{SurfaceControl, Transaction};
use native_surface_session_sdk::SurfaceSession;
use native_windowless_window_manager_sdk::WindowlessWindowManager;
use std::sync::{Arc, Mutex};
struct Fields {
    _icon: Option<native_drawable_client::Drawable>, _resizing_icon_view: Option<native_view_client::ViewMember>,
    _view_host: Option<native_application_abi::LocalFieldValue>, host: Option<SurfaceControl>, icon: Option<SurfaceControl>,
    background: Option<SurfaceControl>, gap: Option<SurfaceControl>, screenshot: Option<SurfaceControl>,
    shown: bool, resizing: bool, old_bounds: [i32; 4], resizing_bounds: [i32; 4], _temp: [i32; 4],
    _fade: Option<native_value_animator_client::ValueAnimator>, _screenshot_animation: Option<native_value_animator_client::ValueAnimator>,
    _icon_size: i32, _x: i32, _y: i32, _running_animation_count: i32,
}
/// Same Shell subclass with the actual Frame WindowlessWindowManager superclass.
pub struct SplitDecorManager {
    _base: WindowlessWindowManager, _icons: Arc<IconProvider>, _session: SurfaceSession, fields: Mutex<Fields>,
}
impl SplitDecorManager {
    /// Super(config,null,null) precedes subclass field/constructor assignments.
    pub fn new(configuration: &Configuration, icons: Arc<IconProvider>, session: SurfaceSession)
        -> Result<Arc<Self>, CallbackFailure> {
        let base = WindowlessWindowManager::new_null_surface(Some(configuration))?;
        Ok(Arc::new(Self { _base: base, _icons: icons, _session: session, fields: Mutex::new(Fields {
            _icon: None, _resizing_icon_view: None, _view_host: None, host: None, icon: None, background: None,
            gap: None, screenshot: None, shown: false, resizing: false, old_bounds: [0; 4], resizing_bounds: [0; 4],
            _temp: [0; 4], _fade: None, _screenshot_animation: None, _icon_size: 0, _x: 0, _y: 0,
            _running_animation_count: 0 }) }))
    }
    /// Original release on the selected never-inflated constructor state. No
    /// active animator or ViewHost release is falsely substituted by dropping a lease.
    pub fn release(&self, transaction: &Transaction) -> Result<(), CallbackFailure> {
        { let fields = self.fields.lock().unwrap();
            if fields._fade.is_some() || fields._screenshot_animation.is_some() || fields._view_host.is_some() {
                return Err(unfinished("SplitDecor active animator/ViewHost release"));
            }
        }
        // Each remove precedes clearing the corresponding SAME original field.
        // Do not hold a private Rust guard across a Frame call or final destructor.
        for selected in [0, 1, 2, 3] {
            let surface = { let fields = self.fields.lock().unwrap(); match selected {
                0 => fields.icon.clone(), 1 => fields.background.clone(), 2 => fields.gap.clone(), _ => fields.screenshot.clone(),
            } };
            if let Some(surface) = surface {
                transaction.remove(Some(&surface))?;
                let retired = { let mut fields = self.fields.lock().unwrap(); match selected {
                    0 => fields.icon.take(), 1 => fields.background.take(), 2 => fields.gap.take(), _ => fields.screenshot.take(),
                } }; drop(retired);
            }
        }
        let (host, icon, view) = { let mut fields = self.fields.lock().unwrap();
            let old = (fields.host.take(), fields._icon.take(), fields._resizing_icon_view.take());
            fields.resizing = false; fields.shown = false; fields.old_bounds = [0; 4]; fields.resizing_bounds = [0; 4]; old };
        drop(host); drop(icon); drop(view); Ok(())
    }
}
fn unfinished(path: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        format!("NativeBoundary: unimplemented original {path}")))
}
