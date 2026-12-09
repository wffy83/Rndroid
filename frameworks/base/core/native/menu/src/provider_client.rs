// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/ActionProvider.java
//   Copyright (C) 2011 The Android Open Source Project

//! Safe declarations and calls for the original Android ActionProvider.
use super::{
    abi::{
        ActionExpand, ActionProviderCalls, ActionProviderDeclaration, ActionVisibility,
        ProviderQuery,
    },
    callback_reference, check, handle_callback, receive, receive_optional, Menu, MenuItem, Result,
    SubMenu,
};
use crate::{ConstructorContext, ViewResult};
use native_application_abi::Reference;
use std::{ffi::c_void, rc::Rc};

/// Application overrides for one actual ActionProvider. Each call uses the creating Looper.
pub trait ActionProviderCallbacks: 'static {
    /// Creates the action view for the no-argument request.
    fn create_action_view(&self) -> Result<Option<ViewResult>>;

    /// Creates the action view for the supplied item.
    fn create_action_view_for_item(&self, _item: &MenuItem) -> Result<Option<ViewResult>> {
        self.create_action_view()
    }

    /// Handles an item selection after the earlier click and launch paths.
    fn perform_default_action(&self) -> Result<bool> {
        Ok(false)
    }

    /// Reports whether the associated item should open a submenu.
    fn has_submenu(&self) -> Result<bool> {
        Ok(false)
    }

    /// Updates the original submenu before presentation.
    fn prepare_submenu(&self, _submenu: &SubMenu) -> Result<()> {
        Ok(())
    }

    /// Reports whether this provider controls item visibility.
    fn overrides_item_visibility(&self) -> Result<bool> {
        Ok(false)
    }

    /// Reports the visibility supplied by this provider.
    fn is_visible(&self) -> Result<bool> {
        Ok(true)
    }
}

/// The original ActionProvider allocated on its application Looper.
#[derive(Clone)]
pub struct ActionProvider(pub(super) Reference);

impl ActionProvider {
    /// Creates the provider with the original Context and its owner-local overrides.
    pub fn new<T: ActionProviderCallbacks>(
        context: &ConstructorContext,
        operations: Rc<T>,
    ) -> Result<Self> {
        let instance = callback_reference(operations);
        let declaration = ActionProviderDeclaration {
            instance: &instance,
            calls: ActionProviderCalls {
                query: query::<T>,
                action_view: action_view::<T>,
                prepare_submenu: prepare_submenu::<T>,
            },
        };
        receive(|output| unsafe { native_action_provider_sdk_new(context, &declaration, output) })
            .map(Self)
    }

    /// Requests this provider's action view for an item, or the original no-argument overload.
    pub fn action_view(&self, item: Option<&MenuItem>) -> Result<Option<ViewResult>> {
        receive_optional(|present, output| unsafe {
            native_action_provider_sdk_view(&self.0, item.map(|item| &item.0), present, output)
        })
        .map(|value| value.map(ViewResult::from_owned))
    }

    /// Reports whether the provider supplies item visibility.
    pub fn overrides_item_visibility(&self) -> Result<bool> {
        self.query(ProviderQuery::OverridesVisibility)
    }

    /// Returns the provider's current visibility.
    pub fn is_visible(&self) -> Result<bool> {
        self.query(ProviderQuery::IsVisible)
    }

    /// Returns whether this provider supplies a submenu.
    pub fn has_submenu(&self) -> Result<bool> {
        self.query(ProviderQuery::HasSubMenu)
    }

    /// Invokes this provider's default action.
    pub fn perform_default_action(&self) -> Result<bool> {
        self.query(ProviderQuery::PerformDefaultAction)
    }

    fn query(&self, query: ProviderQuery) -> Result<bool> {
        receive(|output| unsafe { native_action_provider_sdk_query(&self.0, query as u32, output) })
    }

    /// Invokes the callback that populates the actual submenu.
    pub fn prepare_submenu(&self, submenu: &SubMenu) -> Result<()> {
        check(unsafe { native_action_provider_sdk_prepare(&self.0, &submenu.0 .0) })
    }

    /// Notifies the item that its provider visibility may have changed.
    pub fn refresh_visibility(&self) -> Result<()> {
        check(unsafe { native_action_provider_sdk_refresh(&self.0) })
    }

    /// Replaces the provider's original visibility listener.
    pub fn set_visibility_listener<F>(&self, listener: Option<Rc<F>>) -> Result<()>
    where
        F: Fn(bool) -> Result<()> + 'static,
    {
        let listener = listener.map(callback_reference);
        let descriptor = listener.as_ref().map(|instance| ActionVisibility {
            instance,
            changed: visibility::<F>,
        });
        check(unsafe {
            native_action_provider_sdk_visibility_listener(&self.0, descriptor.as_ref())
        })
    }
}

/// The item's callbacks that can veto action-view expansion or collapse.
pub trait ActionExpandListener: 'static {
    /// Returns whether the requested expansion should proceed.
    fn expand(&self, item: &MenuItem) -> Result<bool>;
    /// Returns whether the requested collapse should proceed.
    fn collapse(&self, item: &MenuItem) -> Result<bool>;
}

impl MenuItem {
    /// Returns the same ActionProvider installed in this item.
    pub fn action_provider(&self) -> Result<Option<ActionProvider>> {
        receive_optional(|present, output| unsafe {
            native_menu_item_sdk_provider(&self.0, present, output)
        })
        .map(|value| value.map(ActionProvider))
    }

    /// Replaces this item's ActionProvider and its cached action view.
    pub fn set_action_provider(&self, provider: Option<&ActionProvider>) -> Result<()> {
        check(unsafe {
            native_menu_item_sdk_set_provider(&self.0, provider.map(|provider| &provider.0))
        })
    }

    /// Sets the callbacks that run before an action view expands or collapses.
    pub fn set_action_expand_listener<T: ActionExpandListener>(
        &self,
        listener: Option<Rc<T>>,
    ) -> Result<()> {
        let listener = listener.map(callback_reference);
        let descriptor = listener.as_ref().map(|instance| ActionExpand {
            instance,
            expand: expand::<T>,
            collapse: collapse::<T>,
        });
        check(unsafe { native_menu_item_sdk_action_expand_listener(&self.0, descriptor.as_ref()) })
    }
}

// API: M:android.view.ActionProvider#overridesItemVisibility(), M:android.view.ActionProvider#isVisible(), M:android.view.ActionProvider#hasSubMenu(), M:android.view.ActionProvider#onPerformDefaultAction()
unsafe extern "C" fn query<T: ActionProviderCallbacks>(
    data: *const c_void,
    query: u32,
    output: *mut bool,
) -> *mut c_void {
    let provider = unsafe { &*data.cast::<T>() };
    handle_callback(|| {
        let value = match ProviderQuery::try_from(query)
            .map_err(|()| native_throwable_sdk::illegal_argument_message(None))?
        {
            ProviderQuery::OverridesVisibility => provider.overrides_item_visibility()?,
            ProviderQuery::IsVisible => provider.is_visible()?,
            ProviderQuery::HasSubMenu => provider.has_submenu()?,
            ProviderQuery::PerformDefaultAction => provider.perform_default_action()?,
        };
        unsafe { output.write(value) };
        Ok(())
    })
}

// API: M:android.view.ActionProvider#onCreateActionView(), M:android.view.ActionProvider#onCreateActionView(android.view.MenuItem)
unsafe extern "C" fn action_view<T: ActionProviderCallbacks>(
    data: *const c_void,
    item: Option<&Reference>,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    let provider = unsafe { &*data.cast::<T>() };
    handle_callback(|| {
        let view = if let Some(item) = item {
            provider.create_action_view_for_item(&MenuItem(item.clone()))?
        } else {
            provider.create_action_view()?
        };
        unsafe {
            present.write(view.is_some());
            if let Some(view) = view {
                output.write(view.view().as_reference().clone());
            }
        }
        Ok(())
    })
}

// API: M:android.view.ActionProvider#onPrepareSubMenu(android.view.SubMenu)
unsafe extern "C" fn prepare_submenu<T: ActionProviderCallbacks>(
    data: *const c_void,
    menu: &Reference,
) -> *mut c_void {
    let provider = unsafe { &*data.cast::<T>() };
    handle_callback(|| provider.prepare_submenu(&SubMenu(Menu(menu.clone()))))
}

// API: M:android.view.ActionProvider.VisibilityListener#onActionProviderVisibilityChanged(boolean)
unsafe extern "C" fn visibility<F>(data: *const c_void, visible: bool) -> *mut c_void
where
    F: Fn(bool) -> Result<()> + 'static,
{
    let listener = unsafe { &*data.cast::<F>() };
    handle_callback(|| listener(visible))
}

// API: M:android.view.MenuItem.OnActionExpandListener#onMenuItemActionExpand(android.view.MenuItem)
unsafe extern "C" fn expand<T: ActionExpandListener>(
    data: *const c_void,
    item: &Reference,
    output: *mut bool,
) -> *mut c_void {
    let listener = unsafe { &*data.cast::<T>() };
    handle_callback(|| {
        let expand = listener.expand(&MenuItem(item.clone()))?;
        unsafe { output.write(expand) };
        Ok(())
    })
}

// API: M:android.view.MenuItem.OnActionExpandListener#onMenuItemActionCollapse(android.view.MenuItem)
unsafe extern "C" fn collapse<T: ActionExpandListener>(
    data: *const c_void,
    item: &Reference,
    output: *mut bool,
) -> *mut c_void {
    let listener = unsafe { &*data.cast::<T>() };
    handle_callback(|| {
        let collapse = listener.collapse(&MenuItem(item.clone()))?;
        unsafe { output.write(collapse) };
        Ok(())
    })
}

extern "C" {
    fn native_action_provider_sdk_new(
        context: &ConstructorContext,
        declaration: &ActionProviderDeclaration<'_>,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_action_provider_sdk_view(
        input: &Reference,
        for_item: Option<&Reference>,
        present: *mut bool,
        output: *mut crate::object_abi::Object,
    ) -> *mut c_void;
    fn native_action_provider_sdk_query(
        input: &Reference,
        query: u32,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_action_provider_sdk_prepare(input: &Reference, submenu: &Reference) -> *mut c_void;
    fn native_action_provider_sdk_refresh(input: &Reference) -> *mut c_void;
    fn native_action_provider_sdk_visibility_listener(
        input: &Reference,
        listener: Option<&ActionVisibility<'_>>,
    ) -> *mut c_void;
    fn native_menu_item_sdk_provider(
        input: &Reference,
        present: *mut bool,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_menu_item_sdk_set_provider(
        input: &Reference,
        provider: Option<&Reference>,
    ) -> *mut c_void;
    fn native_menu_item_sdk_action_expand_listener(
        input: &Reference,
        listener: Option<&ActionExpand<'_>>,
    ) -> *mut c_void;
}
