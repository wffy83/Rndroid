// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActionBar's original list navigation and deprecated queries.

use super::{action_bar_lease, bar, finish, OwnerLocalValue, Reference, Result};
use crate::{
    native_adapter::{acquire_spinner_adapter, ItemSelectedListener},
    native_view::ViewReference,
};
use native_handler_runtime::{CallbackFailure, LooperError};
use std::{ffi::c_void, sync::Arc};

type NavigationCallback = unsafe extern "C" fn(*const c_void, i32, i64) -> *mut c_void;

struct Listener { object: Reference, callback: NavigationCallback }

struct NavItemSelectedListener(Option<OwnerLocalValue<Listener>>);

impl ItemSelectedListener for NavItemSelectedListener {
    fn on_item_selected(&self, _parent: &ViewReference, _child: Option<&ViewReference>, position: i32, id: i64)
        -> Result<()> {
        let Some(listener) = self.0.as_ref() else { return Ok(()); };
        listener.with(|listener| {
            let error = unsafe { (listener.callback)(listener.object.as_ptr(), position, id) };
            if error.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
        }).map_err(CallbackFailure::new)?
    }

    fn on_nothing_selected(&self, _parent: &ViewReference) -> Result<()> { Ok(()) }
}

/// # Safety
/// Same retained ActionBar, adapter and optional declared callback on their original Looper.
// API: M:android.app.ActionBar#setListNavigationCallbacks(android.widget.SpinnerAdapter,android.app.ActionBar.OnNavigationListener)
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_set_list_navigation(
    input: &Reference, adapter: Option<&Reference>, object: Option<&Reference>,
    callback: Option<NavigationCallback>,
) -> *mut c_void {
    finish((|| {
        let lease = action_bar_lease(input)?;
        let adapter = adapter.map(acquire_spinner_adapter).transpose()?;
        let callback = match (object, callback) {
            (Some(object), Some(callback)) => {
                let local = OwnerLocalValue::bind(Listener { object: object.clone(), callback }, Some(lease.code.clone()))
                    .map_err(|_| CallbackFailure::new(LooperError::WrongThread))?;
                Some(local)
            }
            _ => None,
        };
        match &lease.bar {
            super::ActivityActionBar::Toolbar(bar) => unsafe {
                bar.set_list_navigation_callbacks(adapter, Arc::new(NavItemSelectedListener(callback)))
            },
            super::ActivityActionBar::WindowDecor(_) => Err(unpaired()),
        }
    })())
}

/// # Safety
/// Same retained ActionBar on its original Looper.
// API: M:android.app.ActionBar#setNavigationMode(int), M:android.app.ActionBar#setSelectedNavigationItem(int)
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_navigate(input: &Reference, select: bool, value: i32) -> *mut c_void {
    finish(bar(input).and_then(|bar| {
        match bar {
            super::ActivityActionBar::Toolbar(bar) => {
                if select { bar.set_selected_navigation_item(value) } else { unsafe { bar.set_navigation_mode(value) } }
            }
            super::ActivityActionBar::WindowDecor(_) if select => Err(native_throwable_sdk::illegal_state_message(None)),
            super::ActivityActionBar::WindowDecor(_) if value == 0 => Ok(()),
            super::ActivityActionBar::WindowDecor(_) => Err(unpaired()),
        }
    }))
}

/// # Safety
/// Same retained ToolbarActionBar on its original Looper and writable output.
// API: M:android.app.ActionBar#getNavigationMode(), M:android.app.ActionBar#getNavigationItemCount(), M:android.app.ActionBar#getSelectedNavigationIndex(), M:android.app.ActionBar#getTabCount()
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_navigation_query(input: &Reference, selected_index: bool, output: *mut i32) -> *mut c_void {
    // ToolbarActionBar's public deprecated getters are fixed even while the
    // underlying ToolbarWidgetWrapper contains the original list navigation.
    finish(bar(input).map(|_| unsafe { output.write(if selected_index { -1 } else { 0 }) }))
}

/// # Safety
/// The retained ActionBar belongs to the calling Looper.
// API: M:android.app.ActionBar#newTab(), M:android.app.ActionBar#addTab(android.app.ActionBar.Tab), M:android.app.ActionBar#addTab(android.app.ActionBar.Tab,boolean), M:android.app.ActionBar#addTab(android.app.ActionBar.Tab,int), M:android.app.ActionBar#addTab(android.app.ActionBar.Tab,int,boolean), M:android.app.ActionBar#removeTab(android.app.ActionBar.Tab), M:android.app.ActionBar#removeTabAt(int), M:android.app.ActionBar#removeAllTabs(), M:android.app.ActionBar#selectTab(android.app.ActionBar.Tab), M:android.app.ActionBar#getSelectedTab(), M:android.app.ActionBar#getTabAt(int)
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_tab_operation(
    input: &Reference, _tab: Option<&Reference>, _output: *mut Reference,
) -> *mut c_void {
    // Every ToolbarActionBar tab operation throws before inspecting its arguments.
    finish(bar(input).and_then(|bar| match bar {
        super::ActivityActionBar::Toolbar(bar) => bar.reject_tab_operation(),
        super::ActivityActionBar::WindowDecor(_) => Err(unpaired()),
    }))
}

fn unpaired() -> CallbackFailure {
    crate::native_toolbar::window_decor_action_bar::unpaired("WindowDecorActionBar list and tab navigation")
}
