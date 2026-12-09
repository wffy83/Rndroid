// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Safe ActionBar list navigation on the original UI owner.
#![deny(unsafe_op_in_unsafe_fn)]

use super::{finish, receive, ActionBar, Reference, Result};
use native_handler_runtime::CallbackFailure;
use native_view_client::adapter::SpinnerAdapter;
use std::{ffi::c_void, marker::PhantomData, panic::{catch_unwind, AssertUnwindSafe}, ptr, rc::Rc};

/// A tab handle on its owning Looper. A Toolbar action bar rejects tab operations.
pub struct ActionBarTab(Reference, PhantomData<Rc<()>>);

/// Selection callback on the ActionBar's original Looper. The ToolbarActionBar
/// preserves the Android listener's return type even though it ignores the value.
pub trait OnNavigationListener: 'static {
    /// Receives the selected position and its original adapter ID.
    fn on_navigation_item_selected(&self, position: i32, item_id: i64) -> Result<bool>;
}

impl ActionBar {
    /// Installs the SpinnerAdapter and nullable owner-thread navigation callback.
    pub fn set_list_navigation_callbacks<T: OnNavigationListener>(&self,
        adapter: Option<&SpinnerAdapter>, callback: Option<Rc<T>>) -> Result<()> {
        // API: M:android.app.ActionBar.OnNavigationListener#onNavigationItemSelected(int,long)
        unsafe extern "C" fn selected<T: OnNavigationListener>(object: *const c_void, position: i32, id: i64)
            -> *mut c_void {
            let listener = unsafe { &*object.cast::<T>() };
            let result = catch_unwind(AssertUnwindSafe(|| listener.on_navigation_item_selected(position, id)));
            match result {
                Ok(Ok(_)) => ptr::null_mut(),
                Ok(Err(error)) => error.into_owned_handle(),
                Err(_) => CallbackFailure::new(std::io::Error::other("ActionBar navigation callback panicked"))
                    .into_owned_handle(),
            }
        }
        let object = callback.map(|callback| unsafe {
            Reference::from_raw_parts(Rc::into_raw(callback).cast(), super::retain_listener::<T>, super::release_listener::<T>)
        });
        let listener = object.as_ref().map(|_| selected::<T> as NavigationCallback);
        finish(unsafe {
            native_action_bar_sdk_set_list_navigation(&self.0, adapter.map(SpinnerAdapter::as_reference), object.as_ref(), listener)
        })
    }

    /// Selects the original Toolbar navigation mode.
    pub fn set_navigation_mode(&self, mode: i32) -> Result<()> {
        finish(unsafe { native_action_bar_sdk_navigate(&self.0, false, mode) })
    }

    /// Changes the original list selection while the Toolbar is in list mode.
    pub fn set_selected_navigation_item(&self, position: i32) -> Result<()> {
        finish(unsafe { native_action_bar_sdk_navigate(&self.0, true, position) })
    }

    /// Returns the public ToolbarActionBar navigation mode.
    pub fn navigation_mode(&self) -> Result<i32> {
        receive(|output| unsafe { native_action_bar_sdk_navigation_query(&self.0, false, output) })
    }

    /// Returns the original public ToolbarActionBar item count.
    pub fn navigation_item_count(&self) -> Result<i32> {
        receive(|output| unsafe { native_action_bar_sdk_navigation_query(&self.0, false, output) })
    }

    /// Returns the original ActionBar tab count.
    pub fn tab_count(&self) -> Result<i32> {
        receive(|output| unsafe { native_action_bar_sdk_navigation_query(&self.0, false, output) })
    }

    /// Returns the public ToolbarActionBar selection index.
    pub fn selected_navigation_index(&self) -> Result<i32> {
        receive(|output| unsafe { native_action_bar_sdk_navigation_query(&self.0, true, output) })
    }

    /// Requests a new tab from the original ActionBar.
    pub fn new_tab(&self) -> Result<ActionBarTab> {
        self.read_tab()
    }

    /// Adds a tab with the default position and selection policy.
    pub fn add_tab(&self, tab: Option<&ActionBarTab>) -> Result<()> {
        self.change_tabs(tab)
    }

    /// Adds a tab, specifying whether to select it.
    pub fn add_tab_with_selection(&self, tab: Option<&ActionBarTab>, _selected: bool) -> Result<()> {
        self.change_tabs(tab)
    }

    /// Adds a tab at the given position.
    pub fn add_tab_at(&self, tab: Option<&ActionBarTab>, _position: i32) -> Result<()> {
        self.change_tabs(tab)
    }

    /// Adds a tab at the given position and specifies whether to select it.
    pub fn add_tab_at_with_selection(&self, tab: Option<&ActionBarTab>, _position: i32, _selected: bool) -> Result<()> {
        self.change_tabs(tab)
    }

    /// Removes the supplied tab.
    pub fn remove_tab(&self, tab: Option<&ActionBarTab>) -> Result<()> {
        self.change_tabs(tab)
    }

    /// Removes the tab at the given position.
    pub fn remove_tab_at(&self, _position: i32) -> Result<()> {
        self.change_tabs(None)
    }

    /// Removes all tabs.
    pub fn remove_all_tabs(&self) -> Result<()> {
        self.change_tabs(None)
    }

    /// Selects the supplied tab.
    pub fn select_tab(&self, tab: Option<&ActionBarTab>) -> Result<()> {
        self.change_tabs(tab)
    }

    /// Requests the selected tab from the original ActionBar.
    pub fn selected_tab(&self) -> Result<ActionBarTab> {
        self.read_tab()
    }

    /// Requests the tab at the given position.
    pub fn tab_at(&self, _position: i32) -> Result<ActionBarTab> {
        self.read_tab()
    }

    fn read_tab(&self) -> Result<ActionBarTab> {
        receive(|output| unsafe { native_action_bar_sdk_tab_operation(&self.0, None, output) })
            .map(|reference| ActionBarTab(reference, PhantomData))
    }

    fn change_tabs(&self, tab: Option<&ActionBarTab>) -> Result<()> {
        finish(unsafe { native_action_bar_sdk_tab_operation(&self.0, tab.map(|tab| &tab.0), ptr::null_mut()) })
    }
}

type NavigationCallback = unsafe extern "C" fn(*const c_void, i32, i64) -> *mut c_void;
extern "C" {
    fn native_action_bar_sdk_set_list_navigation(input: &Reference, adapter: Option<&Reference>,
        callback: Option<&Reference>, invoke: Option<NavigationCallback>) -> *mut c_void;
    fn native_action_bar_sdk_navigate(input: &Reference, select: bool, value: i32) -> *mut c_void;
    fn native_action_bar_sdk_navigation_query(input: &Reference, selected_index: bool, output: *mut i32) -> *mut c_void;
    fn native_action_bar_sdk_tab_operation(input: &Reference, tab: Option<&Reference>, output: *mut Reference) -> *mut c_void;
}
