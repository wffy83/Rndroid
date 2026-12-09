// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/app/Fragment.java
//   Copyright (C) 2010 The Android Open Source Project

//! Typed declarations of the original Fragment subclass on its Activity thread.
use super::{abi, checked, Fragment, FragmentSource};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_layout_inflater_client::LayoutInflaterLease;
use native_view_client::{MainLocalValue, View, ViewResult};
use native_view_client::menu::{Menu, MenuInflater, MenuItem};
use std::{ffi::c_void, mem::MaybeUninit, panic::{catch_unwind, AssertUnwindSafe}};

type Result<T> = std::result::Result<T, CallbackFailure>;
type Lifecycle<T> = fn(&T, &Fragment, Option<&Reference>) -> Result<()>;
type CreateView<T> = fn(&T, &Fragment, &LayoutInflaterLease, Option<&View<'_>>, Option<&Reference>)
    -> Result<Option<ViewResult>>;
type ViewCreated<T> = fn(&T, &Fragment, &View<'_>, Option<&Reference>) -> Result<()>;
type CreateOptionsMenu<T> = fn(&T, &Fragment, &Menu, &MenuInflater) -> Result<()>;
type MenuItemSelected<T> = fn(&T, &Fragment, &MenuItem) -> Result<bool>;

/// The original overridden hooks, paired with the subclass field type.
pub struct FragmentCallbacks<T> {
    /// Original onCreate and its nullable saved state.
    pub on_create: Option<Lifecycle<T>>,
    /// Original onResume.
    pub on_resume: Option<Lifecycle<T>>,
    /// Original onPause.
    pub on_pause: Option<Lifecycle<T>>,
    /// Original onDestroy.
    pub on_destroy: Option<Lifecycle<T>>,
    /// Original inflater, nullable container and saved state.
    pub on_create_view: Option<CreateView<T>>,
    /// Original created View and nullable saved state.
    pub on_view_created: Option<ViewCreated<T>>,
    /// Original onDestroyView.
    pub on_destroy_view: Option<Lifecycle<T>>,
    /// Original ComponentCallbacks2 level.
    pub on_trim_memory: Option<fn(&T, &Fragment, i32) -> Result<()>>,
    /// Original creation of this Fragment's options entries.
    pub on_create_options_menu: Option<CreateOptionsMenu<T>>,
    /// Original preparation of its options entries.
    pub on_prepare_options_menu: Option<fn(&T, &Fragment, &Menu) -> Result<()>>,
    /// Original menu-close notification. A custom Activity panel can supply no menu.
    pub on_options_menu_closed: Option<fn(&T, &Fragment, Option<&Menu>) -> Result<()>>,
    /// Original removal of this Fragment's entries during a rebuild.
    pub on_destroy_options_menu: Option<fn(&T, &Fragment) -> Result<()>>,
    /// Original options and context item selection.
    pub on_options_item_selected: Option<MenuItemSelected<T>>,
    /// Original context item selection.
    pub on_context_item_selected: Option<MenuItemSelected<T>>,
    /// Original hide/show notification after the Fragment's View is updated.
    pub on_hidden_changed: Option<fn(&T, &Fragment, bool) -> Result<()>>,
}

impl<T> FragmentCallbacks<T> {
    /// Inherit the Framework implementation for each hook by default.
    pub const INHERITED: Self = Self {
        on_create: None, on_resume: None, on_pause: None, on_destroy: None,
        on_create_view: None, on_view_created: None, on_destroy_view: None,
        on_trim_memory: None,
        on_create_options_menu: None, on_prepare_options_menu: None,
        on_options_menu_closed: None, on_destroy_options_menu: None,
        on_options_item_selected: None, on_context_item_selected: None, on_hidden_changed: None,
    };
}

/// Declares a Fragment subclass using the original Framework callback slots.
pub trait FragmentOverrides<T> {
    /// The hooks implemented by this subclass.
    const CALLBACKS: FragmentCallbacks<T>;
}

const CREATE: u8 = 0;
const RESUME: u8 = 1;
const PAUSE: u8 = 2;
const DESTROY_VIEW: u8 = 3;
const DESTROY: u8 = 4;

impl Fragment {
    /// Constructs the Fragment with the fields already issued on the Activity thread.
    pub fn new<T: 'static, O: FragmentOverrides<T>>(
        name: &[u16], fields: MainLocalValue<T>,
    ) -> Result<(Self, FragmentSource)> {
        extern "C" {
            fn native_fragment_sdk_new(declaration: *const abi::Declaration, output: *mut Fragment,
                source: *mut FragmentSource) -> *mut c_void;
        }
        let callbacks = O::CALLBACKS;
        let declaration = abi::Declaration {
            struct_size: std::mem::size_of::<abi::Declaration>() as u32,
            version: abi::DECLARATION_VERSION,
            local: fields.into_field_value(),
            class_name: name.as_ptr(),
            class_name_length: name.len(),
            on_create: callbacks.on_create.map(|_| lifecycle::<T, O, CREATE> as abi::Lifecycle),
            on_resume: callbacks.on_resume.map(|_| lifecycle::<T, O, RESUME> as abi::Lifecycle),
            on_pause: callbacks.on_pause.map(|_| lifecycle::<T, O, PAUSE> as abi::Lifecycle),
            on_destroy: callbacks.on_destroy.map(|_| lifecycle::<T, O, DESTROY> as abi::Lifecycle),
            on_destroy_view: callbacks.on_destroy_view.map(|_| lifecycle::<T, O, DESTROY_VIEW> as abi::Lifecycle),
            on_create_view: callbacks.on_create_view.map(|_| create_view::<T, O> as abi::CreateView),
            on_view_created: callbacks.on_view_created.map(|_| view_created::<T, O> as abi::ViewCreated),
            on_trim_memory: callbacks.on_trim_memory.map(|_| trim_memory::<T, O> as abi::TrimMemory),
            on_create_options_menu: callbacks.on_create_options_menu.map(|_| create_options_menu::<T, O> as abi::CreateOptionsMenu),
            on_prepare_options_menu: callbacks.on_prepare_options_menu.map(|_| prepare_options_menu::<T, O> as abi::PrepareOptionsMenu),
            on_options_menu_closed: callbacks.on_options_menu_closed.map(|_| options_menu_closed::<T, O> as abi::OptionsMenuClosed),
            on_destroy_options_menu: callbacks.on_destroy_options_menu.map(|_| destroy_options_menu::<T, O> as abi::DestroyOptionsMenu),
            on_options_item_selected: callbacks.on_options_item_selected.map(|_| menu_item_selected::<T, O, false> as abi::MenuItemSelected),
            on_context_item_selected: callbacks.on_context_item_selected.map(|_| menu_item_selected::<T, O, true> as abi::MenuItemSelected),
            on_hidden_changed: callbacks.on_hidden_changed.map(|_| hidden_changed::<T, O> as abi::HiddenChanged),
        };
        let mut fragment = MaybeUninit::uninit();
        let mut source = MaybeUninit::uninit();
        unsafe {
            checked(native_fragment_sdk_new(&declaration, fragment.as_mut_ptr(), source.as_mut_ptr()))?;
            Ok((fragment.assume_init(), source.assume_init()))
        }
    }
}

fn invoke(callback: impl FnOnce() -> Result<()>) -> *mut c_void {
    catch_unwind(AssertUnwindSafe(callback))
        .unwrap_or_else(|_| Err(CallbackFailure::new(std::io::Error::other("Fragment callback panicked"))))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: M:android.app.Fragment#onHiddenChanged(boolean)
unsafe extern "C" fn hidden_changed<T, O: FragmentOverrides<T>>(
    data: *const c_void, fragment: &Fragment, hidden: bool,
) -> *mut c_void {
    invoke(|| {
        let callback = O::CALLBACKS.on_hidden_changed.expect("declared hidden-state notification");
        unsafe { callback(&*data.cast::<T>(), fragment, hidden) }
    })
}

// API: M:android.app.Fragment#onCreate(android.os.Bundle), M:android.app.Fragment#onResume(), M:android.app.Fragment#onPause(), M:android.app.Fragment#onDestroyView(), M:android.app.Fragment#onDestroy()
unsafe extern "C" fn lifecycle<T, O: FragmentOverrides<T>, const EVENT: u8>(
    data: *const c_void, fragment: &Fragment, saved: *const Reference,
) -> *mut c_void {
    invoke(|| {
        let callbacks = O::CALLBACKS;
        let callback = match EVENT {
            CREATE => callbacks.on_create,
            RESUME => callbacks.on_resume,
            PAUSE => callbacks.on_pause,
            DESTROY_VIEW => callbacks.on_destroy_view,
            DESTROY => callbacks.on_destroy,
            _ => unreachable!("issued Fragment lifecycle slot"),
        }.expect("only declared callbacks are issued");
        unsafe { callback(&*data.cast::<T>(), fragment, saved.as_ref()) }
    })
}

// API: M:android.app.Fragment#onCreateView(android.view.LayoutInflater,android.view.ViewGroup,android.os.Bundle)
unsafe extern "C" fn create_view<T, O: FragmentOverrides<T>>(
    data: *const c_void, fragment: &Fragment, inflater: &LayoutInflaterLease, container: Option<&View<'_>>,
    saved: *const Reference, present: *mut bool, output: *mut View<'static>,
) -> *mut c_void {
    invoke(|| {
        let callback = O::CALLBACKS.on_create_view.expect("declared view creation");
        let view = unsafe { callback(&*data.cast::<T>(), fragment, inflater, container, saved.as_ref())? };
        unsafe { present.write(view.is_some()) };
        if let Some(view) = view {
            unsafe { output.write(view.into_view()) };
        }
        Ok(())
    })
}

// API: M:android.app.Fragment#onViewCreated(android.view.View,android.os.Bundle)
unsafe extern "C" fn view_created<T, O: FragmentOverrides<T>>(
    data: *const c_void, fragment: &Fragment, view: &View<'_>, saved: *const Reference,
) -> *mut c_void {
    invoke(|| {
        let callback = O::CALLBACKS.on_view_created.expect("declared view notification");
        unsafe { callback(&*data.cast::<T>(), fragment, view, saved.as_ref()) }
    })
}

// API: M:android.app.Fragment#onTrimMemory(int)
unsafe extern "C" fn trim_memory<T, O: FragmentOverrides<T>>(
    data: *const c_void, fragment: &Fragment, level: i32,
) -> *mut c_void {
    invoke(|| {
        let callback = O::CALLBACKS.on_trim_memory.expect("declared memory notification");
        unsafe { callback(&*data.cast::<T>(), fragment, level) }
    })
}

// API: M:android.app.Fragment#onCreateOptionsMenu(android.view.Menu,android.view.MenuInflater)
unsafe extern "C" fn create_options_menu<T, O: FragmentOverrides<T>>(
    data: *const c_void, fragment: &Fragment, menu: &Reference, inflater: &Reference,
) -> *mut c_void {
    invoke(|| {
        let callback = O::CALLBACKS.on_create_options_menu.expect("declared menu creation");
        unsafe {
            callback(&*data.cast::<T>(), fragment, &Menu::from_callback_reference(menu),
                &MenuInflater::from_callback_reference(inflater))
        }
    })
}

// API: M:android.app.Fragment#onPrepareOptionsMenu(android.view.Menu)
unsafe extern "C" fn prepare_options_menu<T, O: FragmentOverrides<T>>(
    data: *const c_void, fragment: &Fragment, menu: &Reference,
) -> *mut c_void {
    invoke(|| {
        let callback = O::CALLBACKS.on_prepare_options_menu.expect("declared menu preparation");
        unsafe { callback(&*data.cast::<T>(), fragment, &Menu::from_callback_reference(menu)) }
    })
}

// API: M:android.app.Fragment#onOptionsMenuClosed(android.view.Menu)
unsafe extern "C" fn options_menu_closed<T, O: FragmentOverrides<T>>(
    data: *const c_void, fragment: &Fragment, menu: Option<&Reference>,
) -> *mut c_void {
    invoke(|| {
        let callback = O::CALLBACKS.on_options_menu_closed.expect("declared menu close notification");
        let menu = menu.map(|menu| unsafe { Menu::from_callback_reference(menu) });
        unsafe { callback(&*data.cast::<T>(), fragment, menu.as_ref()) }
    })
}

// API: M:android.app.Fragment#onDestroyOptionsMenu()
unsafe extern "C" fn destroy_options_menu<T, O: FragmentOverrides<T>>(
    data: *const c_void, fragment: &Fragment,
) -> *mut c_void {
    invoke(|| {
        let callback = O::CALLBACKS.on_destroy_options_menu.expect("declared menu destruction");
        unsafe { callback(&*data.cast::<T>(), fragment) }
    })
}

// API: M:android.app.Fragment#onOptionsItemSelected(android.view.MenuItem), M:android.app.Fragment#onContextItemSelected(android.view.MenuItem)
unsafe extern "C" fn menu_item_selected<T, O: FragmentOverrides<T>, const CONTEXT: bool>(
    data: *const c_void, fragment: &Fragment, item: &Reference, selected: *mut bool,
) -> *mut c_void {
    invoke(|| {
        let callbacks = O::CALLBACKS;
        let callback = if CONTEXT { callbacks.on_context_item_selected } else { callbacks.on_options_item_selected }
            .expect("declared menu selection");
        let item = unsafe { MenuItem::from_callback_reference(item) };
        unsafe { selected.write(callback(&*data.cast::<T>(), fragment, &item)?) };
        Ok(())
    })
}
