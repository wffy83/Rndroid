// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/MenuInflater.java
//   Copyright (C) 2006 The Android Open Source Project

//! Actual APP methods and factories referenced by the original menu XML.
use super::{
    abi::{ItemInvoke, MenuDeclaration, MenuDeclarationCalls},
    callback_reference, handle_callback, ActionProvider, MenuItem, Result,
};
use crate::{ConstructorContext, ViewResult};
use native_application_abi::Reference;
use std::{ffi::c_void, rc::Rc};

/// A resolved XML click method.
pub type MenuOnClick = Rc<dyn Fn(&MenuItem) -> Result<bool>>;

/// The APP component's finite declarations for MenuInflater on its original Looper.
pub trait MenuDeclarations: 'static {
    /// Resolves the named click method at inflation time.
    /// A handler corresponding to a Java void method returns true on success.
    fn on_click(&self, _name: &[u16]) -> Result<Option<MenuOnClick>> {
        Ok(None)
    }

    /// Calls the named action View constructor with the actual inflater Context.
    fn action_view(
        &self,
        _name: &[u16],
        _context: &ConstructorContext,
    ) -> Result<Option<ViewResult>> {
        Ok(None)
    }

    /// Calls the named provider constructor with the actual inflater Context.
    fn action_provider(
        &self,
        _name: &[u16],
        _context: &ConstructorContext,
    ) -> Result<Option<ActionProvider>> {
        Ok(None)
    }
}

pub(crate) fn with_declaration<T: MenuDeclarations, R>(
    owner: Rc<T>,
    install: impl FnOnce(&MenuDeclaration<'_, ConstructorContext>) -> Result<R>,
) -> Result<R> {
    let instance = callback_reference(owner);
    install(&MenuDeclaration {
        instance: &instance,
        calls: MenuDeclarationCalls {
            click: resolve_click::<T>,
            view: action_view::<T>,
            provider: action_provider::<T>,
        },
    })
}

// API: M:android.view.MenuInflater#inflate(int,android.view.Menu)
unsafe extern "C" fn resolve_click<T: MenuDeclarations>(
    data: *const c_void,
    name: *const u16,
    length: usize,
    present: *mut bool,
    receiver: *mut Reference,
    callback: *mut ItemInvoke,
) -> *mut c_void {
    let owner = unsafe { &*data.cast::<T>() };
    let name = unsafe { std::slice::from_raw_parts(name, length) };
    handle_callback(|| unsafe { emit_menu_click(owner, name, present, receiver, callback) })
}

/// Encodes a resolved click declaration for the image's menu callback.
/// # Safety
/// Nonnull and writable result slots from the live caller, valid through return.
unsafe fn emit_menu_click(
    owner: &dyn MenuDeclarations,
    name: &[u16],
    present: *mut bool,
    receiver: *mut Reference,
    callback: *mut ItemInvoke,
) -> Result<()> {
    let click = owner.on_click(name)?;
    unsafe {
        present.write(click.is_some());
        if let Some(click) = click {
            receiver.write(callback_reference(Rc::new(click)));
            callback.write(call_click);
        }
    }
    Ok(())
}

// API: M:android.view.MenuItem.OnMenuItemClickListener#onMenuItemClick(android.view.MenuItem)
unsafe extern "C" fn call_click(
    data: *const c_void,
    item: &Reference,
    output: *mut bool,
) -> *mut c_void {
    let click = unsafe { &*data.cast::<MenuOnClick>() };
    handle_callback(|| {
        let handled = click(&MenuItem(item.clone()))?;
        unsafe { output.write(handled) };
        Ok(())
    })
}

// API: M:android.view.MenuInflater#inflate(int,android.view.Menu)
unsafe extern "C" fn action_view<T: MenuDeclarations>(
    data: *const c_void,
    name: *const u16,
    length: usize,
    context: &ConstructorContext,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    let owner = unsafe { &*data.cast::<T>() };
    let name = unsafe { std::slice::from_raw_parts(name, length) };
    handle_callback(|| {
        let view = owner.action_view(name, context)?;
        unsafe { emit_menu_view(view, present, output) };
        Ok(())
    })
}

/// Encodes a named action View for the image's menu callback.
/// # Safety
/// Nonnull and writable result slots from the live caller, valid through return.
pub unsafe fn emit_menu_view(
    view: Option<ViewResult>,
    present: *mut bool,
    output: *mut Reference,
) {
    unsafe {
        present.write(view.is_some());
        if let Some(view) = view {
            output.write(view.view().as_reference().clone());
        }
    }
}

// API: M:android.view.MenuInflater#inflate(int,android.view.Menu)
unsafe extern "C" fn action_provider<T: MenuDeclarations>(
    data: *const c_void,
    name: *const u16,
    length: usize,
    context: &ConstructorContext,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    let owner = unsafe { &*data.cast::<T>() };
    let name = unsafe { std::slice::from_raw_parts(name, length) };
    handle_callback(|| {
        let provider = owner.action_provider(name, context)?;
        unsafe { emit_menu_provider(provider, present, output) };
        Ok(())
    })
}

/// Encodes a named action provider for the image's menu callback.
/// # Safety
/// Nonnull and writable result slots from the live caller, valid through return.
pub unsafe fn emit_menu_provider(
    provider: Option<ActionProvider>,
    present: *mut bool,
    output: *mut Reference,
) {
    unsafe {
        present.write(provider.is_some());
        if let Some(provider) = provider {
            output.write(provider.0);
        }
    }
}
