// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original BackgroundWindowManager constructor and reached display-bounds assignment.
use crate::display_layout::DisplayLayout;
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_surface_control_sdk::{SurfaceControl, Transaction};
use native_windowless_window_manager_sdk::WindowlessWindowManager;
use std::sync::{Arc, Mutex, MutexGuard};
struct Fields {
    display_bounds: Option<Arc<Mutex<[i32; 4]>>>,
    current_state: i32,
    _view_host: Option<native_application_abi::LocalFieldValue>,
    _leash: Option<SurfaceControl>,
    _background_view: Option<native_view_client::ViewMember>,
    // No positive background view/surface creation occurs in this constructor.
}
/// Same Shell subclass and real Frame WindowlessWindowManager superclass.
pub struct BackgroundWindowManager {
    _superclass: WindowlessWindowManager,
    _context: InwardApplicationContext,
    // Store the original supplier; evaluating it in this ctor would add a Transaction.
    _transaction_factory: fn() -> Result<Transaction, CallbackFailure>,
    fields: Mutex<Fields>,
}
impl BackgroundWindowManager {
    /// Evaluate Resources/config before the real super(config,null,null), then assign fields.
    pub fn new(context: InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        let actual = context.rooted()?;
        let resources = crate::display_layout::context_resources(&Context::from_borrowed(actual.as_abi()))?;
        let configuration = resources.configuration()?;
        let superclass = WindowlessWindowManager::new_null_surface(Some(&configuration))?;
        Ok(Arc::new(Self { _superclass: superclass, _context: context,
            _transaction_factory: Transaction::new,
            fields: Mutex::new(Fields { display_bounds: None, current_state: 0,
                _view_host: None, _leash: None, _background_view: None }) }))
    }
    /// Original assignment of a newly allocated Rect, not replacement of the superclass.
    pub fn on_display_changed(&self, layout: &DisplayLayout) {
        let bounds = Arc::new(Mutex::new([0, 0, layout.width(), layout.height()]));
        let retired = lock(&self.fields).display_bounds.replace(bounds);
        drop(retired);
    }
    /// Original callback only assigns the state; it does not create a view or surface.
    pub fn on_state_changed(&self, state: i32) { lock(&self.fields).current_state = state; }
    /// Original configuration callback updates theme only while entering/active.
    /// Missing views/host/leash are the original warning and normal return,
    /// including a constructor's null fields; no background layer is created.
    pub fn on_configuration_changed(&self) -> Result<(), CallbackFailure> {
        let current = lock(&self.fields).current_state;
        if current != 1 && current != 2 { return Ok(()); }
        let fields = lock(&self.fields);
        let missing = fields._background_view.is_none() || fields._view_host.is_none()
            || fields._leash.is_none();
        drop(fields);
        if missing {
            let _ = native_log_output::warning(native_log_output::SYSTEM, "BackgroundWindowManager",
                "Background view or SurfaceControl does not exist when trying to update theme only!");
            return Ok(());
        }
        Err(unpaired("BackgroundWindowManager existing view theme/layout update is not migrated"))
    }
    /// Original removal checks actual nullable fields. The constructor's null
    /// state returns normally; a future host/surface is never replaced by null.
    pub fn remove_background_layer(&self) -> Result<(), CallbackFailure> {
        let retired = lock(&self.fields)._background_view.take();
        drop(retired);
        let has_host = lock(&self.fields)._view_host.is_some();
        if has_host {
            return Err(unpaired("BackgroundWindowManager existing ViewHost release is not migrated"));
        }
        let has_leash = lock(&self.fields)._leash.is_some();
        if has_leash {
            return Err(unpaired("BackgroundWindowManager existing background surface removal is not migrated"));
        }
        Ok(())
    }
}
fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        format!("NativeDiagnostic: {message}")))
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
