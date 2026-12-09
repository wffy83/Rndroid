// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/ActionMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! Owner-local SDK handle for Android's contextual ActionMode.
#![deny(unsafe_op_in_unsafe_fn)]

#[path = "action_mode_abi.rs"]
pub(crate) mod abi;
#[doc(hidden)]
pub use abi::Starting as WindowActionModeStart;

use crate::{
    menu::{with_declaration, Menu, MenuDeclaration, MenuDeclarations, MenuInflater, MenuItem},
    ConstructorContext, KeyedTag, View, ViewObjectResult, ViewResult,
};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_spannable_client::CharSequence;
use std::{
    ffi::c_void, marker::PhantomData, mem::MaybeUninit,
    panic::{catch_unwind, AssertUnwindSafe}, ptr, rc::Rc,
};

type Result<T> = std::result::Result<T, CallbackFailure>;

/// The original contextual mode, held on its owning UI Looper.
#[derive(Clone)]
pub struct ActionMode(Reference, PhantomData<Rc<()>>);

/// An Activity's inward link to its current mode, usable on the issuing Looper.
/// The link expires when the Window and any outward handles release the mode.
#[derive(Clone)]
pub struct ActionModeMember(Reference, PhantomData<Rc<()>>);

impl ActionModeMember {
    /// Retains the mode link delivered with Activity.onActionModeStarted.
    /// # Safety
    /// The issuer must be the Framework's matching Activity notification.
    #[doc(hidden)]
    pub unsafe fn from_callback_reference(value: &Reference) -> Self {
        Self(value.clone(), PhantomData)
    }

    /// Reads the tag while the original mode is resident.
    pub fn tag(&self) -> Result<Option<KeyedTag>> { mode_tag(&self.0) }

    /// Finishes the live mode. A released mode has already left this Activity.
    pub fn finish(&self) -> Result<()> {
        check(unsafe { native_action_mode_sdk_operation(&self.0, abi::Operation::Finish, None) })
    }
}

/// Receives the original ActionMode lifecycle on the View's Looper.
pub trait ActionModeCallback: 'static {
    /// Sets up the original contextual menu and decides whether to show it.
    fn on_create(&self, mode: &ActionMode, menu: &Menu) -> Result<bool>;
    /// Updates the mode's contextual menu before display or on invalidation.
    fn on_prepare(&self, mode: &ActionMode, menu: &Menu) -> Result<bool>;
    /// Handles a click on this mode's original item.
    fn on_action_item_clicked(&self, mode: &ActionMode, item: &MenuItem) -> Result<bool>;
    /// Runs when this mode finishes.
    fn on_destroy(&self, mode: &ActionMode) -> Result<()>;
}

/// The original Window callback argument on its owning Looper. An Activity can
/// pass it onward to the mode it supplies.
pub struct WindowActionModeCallback(abi::Listener, PhantomData<Rc<()>>);

/// A synchronous primary ActionMode request and its original superclass call.
pub struct WindowActionModeRequest<'a>(&'a WindowActionModeStart<'a>, PhantomData<Rc<()>>);

impl<'a> WindowActionModeRequest<'a> {
    /// Borrows the actual callback arguments issued for this Activity invocation.
    /// # Safety
    /// The caller holds the original owner loan until this request has returned.
    #[doc(hidden)]
    pub unsafe fn from_owner(start: &'a WindowActionModeStart<'a>) -> Self {
        Self(start, PhantomData)
    }

    /// Retains the same wrapped callback for creating or updating a mode.
    pub fn callback(&self) -> WindowActionModeCallback {
        let listener = self.0.listener;
        WindowActionModeCallback(abi::Listener {
            instance: listener.instance.clone(), invoke: listener.invoke,
        }, PhantomData)
    }

    /// Runs the inherited primary ActionBar handling synchronously.
    pub fn inherited(&self) -> Result<Option<ActionMode>> {
        receive_optional(|present, output| unsafe { (self.0.inherited)(self.0.base, present, output) })
            .map(|mode| mode.map(|mode| ActionMode(mode, PhantomData)))
    }
}

impl WindowActionModeCallback {
    fn dispatch(&self, event: abi::Event, mode: &ActionMode, argument: Option<&Reference>) -> Result<bool> {
        let mut handled = false;
        check(unsafe { (self.0.invoke)(self.0.instance.as_ptr(), event, Some(&mode.0), argument,
            0, 0, false, &mut handled) })?;
        Ok(handled)
    }
}

impl ActionModeCallback for WindowActionModeCallback {
    fn on_create(&self, mode: &ActionMode, menu: &Menu) -> Result<bool> {
        self.dispatch(abi::Event::Create, mode, Some(menu.as_reference()))
    }
    fn on_prepare(&self, mode: &ActionMode, menu: &Menu) -> Result<bool> {
        self.dispatch(abi::Event::Prepare, mode, Some(menu.as_reference()))
    }
    fn on_action_item_clicked(&self, mode: &ActionMode, item: &MenuItem) -> Result<bool> {
        self.dispatch(abi::Event::ItemClicked, mode, Some(item.as_reference()))
    }
    fn on_destroy(&self, mode: &ActionMode) -> Result<()> {
        self.dispatch(abi::Event::Destroy, mode, None).map(|_| ())
    }
}

impl View<'_> {
    /// Starts a primary contextual action mode through the original ViewParent.
    /// Returns None when the parent or the create callback declines the request.
    pub fn start_action_mode<T: ActionModeCallback>(&self, callback: Rc<T>) -> Result<Option<ActionMode>> {
        let listener = callback_declaration(callback, invoke_action_mode::<T>);
        receive_optional(|present, output| unsafe {
            native_view_sdk_start_action_mode(self.as_reference(), &listener, present, output)
        }).map(|mode| mode.map(|mode| ActionMode(mode, PhantomData)))
    }
}

pub(crate) fn callback_declaration<T: 'static>(callback: Rc<T>, invoke: abi::Invoke) -> abi::Listener {
    let instance = unsafe {
        Reference::from_raw_parts(Rc::into_raw(callback).cast(), retain::<T>, release::<T>)
    };
    abi::Listener { instance, invoke }
}

// API: M:android.view.View#startActionMode(android.view.ActionMode.Callback), M:android.widget.AbsListView#setMultiChoiceModeListener(android.widget.AbsListView.MultiChoiceModeListener)
unsafe extern "C" fn retain<T>(callback: *const c_void) {
    unsafe { Rc::increment_strong_count(callback.cast::<T>()) };
}

// API: M:android.view.View#startActionMode(android.view.ActionMode.Callback), M:android.widget.AbsListView#setMultiChoiceModeListener(android.widget.AbsListView.MultiChoiceModeListener)
unsafe extern "C" fn release<T>(callback: *const c_void) {
    drop(unsafe { Rc::from_raw(callback.cast::<T>()) });
}

// API: M:android.view.View#startActionMode(android.view.ActionMode.Callback)
unsafe extern "C" fn invoke_action_mode<T: ActionModeCallback>(
    callback: *const c_void, event: abi::Event, mode: Option<&Reference>, argument: Option<&Reference>,
    _position: i32, _id: i64, _checked: bool, handled: &mut bool,
) -> *mut c_void {
    let callback = unsafe { &*callback.cast::<T>() };
    let result = catch_unwind(AssertUnwindSafe(|| {
        let mode = unsafe { ActionMode::from_callback_reference(mode.ok_or_else(native_throwable_sdk::null_pointer_failure)?) };
        let argument = || argument.ok_or_else(native_throwable_sdk::null_pointer_failure);
        *handled = match event {
            abi::Event::Create => callback.on_create(&mode, &Menu::from_owner(argument()?.clone()))?,
            abi::Event::Prepare => callback.on_prepare(&mode, &Menu::from_owner(argument()?.clone()))?,
            abi::Event::ItemClicked => {
                let item = unsafe { MenuItem::from_callback_reference(argument()?) };
                callback.on_action_item_clicked(&mode, &item)?
            }
            abi::Event::Destroy => {
                callback.on_destroy(&mode)?;
                false
            }
            abi::Event::CheckedChanged => return Err(native_throwable_sdk::illegal_argument_message(None)),
        };
        Ok(())
    }));
    result.unwrap_or_else(|_| Err(CallbackFailure::new(std::io::Error::other("ActionMode callback panicked"))))
        .err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

impl ActionMode {
    /// Transfers this same mode back to the Window callback's caller.
    #[doc(hidden)]
    pub fn into_reference(self) -> Reference { self.0 }

    /// Adopts a strong reference to the original mode passed by Framework.
    /// # Safety
    /// The reference must be the exact ActionMode supplied to this APP callback.
    #[doc(hidden)]
    pub unsafe fn from_callback_reference(mode: &Reference) -> Self {
        Self(mode.clone(), PhantomData)
    }

    /// Finishes this mode and invokes its existing destroy callback once.
    pub fn finish(&self) -> Result<()> { self.operate(abi::Operation::Finish, None) }

    /// Runs the original prepare callback on the current menu.
    pub fn invalidate(&self) -> Result<()> { self.operate(abi::Operation::Invalidate, None) }

    /// Invalidates the content rectangle for a mode that supports dynamic positioning.
    pub fn invalidate_content_rect(&self) {
        // StandaloneActionMode inherits the base ActionMode method.
    }

    /// Asks the mode to hide temporarily. The original standalone mode stays visible.
    pub fn hide(&self, _duration_millis: i64) {
        // StandaloneActionMode inherits the base ActionMode method.
    }

    /// Returns this mode's original contextual menu.
    pub fn menu(&self) -> Result<Menu> {
        receive(|output| unsafe { native_action_mode_sdk_get_menu(&self.0, output) }).map(Menu::from_owner)
    }

    /// Creates a MenuInflater using the mode's original Context and theme.
    pub fn menu_inflater(&self) -> Result<MenuInflater> { self.inflater(None) }

    /// Creates the mode's inflater with the actual APP XML callback declarations.
    pub fn menu_inflater_with_declarations<T: MenuDeclarations>(&self, owner: Rc<T>) -> Result<MenuInflater> {
        with_declaration(owner, |declared| self.inflater(Some(declared)))
    }

    /// Sets or clears the contextual title.
    pub fn set_title(&self, value: Option<&CharSequence>) -> Result<()> {
        self.operate(abi::Operation::Title, value.map(CharSequence::as_reference))
    }

    /// Resolves a title in the mode's Context. Zero clears it.
    pub fn set_title_resource(&self, resource: u32) -> Result<()> {
        check(unsafe { native_action_mode_sdk_title_resource(&self.0, false, resource) })
    }

    /// Sets or clears the contextual subtitle.
    pub fn set_subtitle(&self, value: Option<&CharSequence>) -> Result<()> {
        self.operate(abi::Operation::Subtitle, value.map(CharSequence::as_reference))
    }

    /// Resolves a subtitle in the mode's Context. Zero clears it.
    pub fn set_subtitle_resource(&self, resource: u32) -> Result<()> {
        check(unsafe { native_action_mode_sdk_title_resource(&self.0, true, resource) })
    }

    /// Sets or clears the replacement contextual content.
    pub fn set_custom_view(&self, view: Option<&View<'_>>) -> Result<()> {
        self.operate(abi::Operation::CustomView, view.map(View::as_reference))
    }

    /// Returns this mode's custom content while the View is alive.
    pub fn custom_view(&self) -> Result<Option<ViewResult>> {
        receive_optional(|present, output| unsafe { native_action_mode_sdk_get_custom_view(&self.0, present, output) })
            .map(|view| view.map(ViewResult::from_owned))
    }

    /// Lets the title yield to action items when there is little room.
    pub fn set_title_optional_hint(&self, optional: bool) -> Result<()> {
        self.set_property(abi::Property::TitleOptionalHint, i32::from(optional))
    }

    /// Returns the hint supplied to this particular mode.
    pub fn title_optional_hint(&self) -> Result<bool> { self.property(abi::Property::TitleOptionalHint).map(|v| v != 0) }

    /// Returns whether the currently associated contextual view treats its title as optional.
    pub fn is_title_optional(&self) -> Result<bool> { self.property(abi::Property::TitleOptional).map(|v| v != 0) }

    /// Sets the original Android action mode type.
    pub fn set_type(&self, mode: i32) -> Result<()> { self.set_property(abi::Property::Type, mode) }

    /// Returns the original Android action mode type.
    pub fn mode_type(&self) -> Result<i32> { self.property(abi::Property::Type) }

    /// Returns the original contextual title.
    pub fn title(&self) -> Result<Option<CharSequence>> { self.label(false) }

    /// Returns the original contextual subtitle.
    pub fn subtitle(&self) -> Result<Option<CharSequence>> { self.label(true) }

    /// Associates an original owner-local typed tag object with this mode.
    pub fn set_tag(&self, value: Option<&KeyedTag>) -> Result<()> {
        check(unsafe { native_action_mode_sdk_tag(&self.0, true, value.map(KeyedTag::as_reference), ptr::null_mut(), ptr::null_mut()) })
    }

    /// Reads the same original tag object, if one is set.
    pub fn tag(&self) -> Result<Option<KeyedTag>> {
        mode_tag(&self.0)
    }

    fn operate(&self, op: abi::Operation, argument: Option<&Reference>) -> Result<()> {
        check(unsafe { native_action_mode_sdk_operation(&self.0, op, argument) })
    }

    fn property(&self, property: abi::Property) -> Result<i32> {
        receive(|output| unsafe { native_action_mode_sdk_property(&self.0, property, None, output) })
    }

    fn set_property(&self, property: abi::Property, value: i32) -> Result<()> {
        check(unsafe { native_action_mode_sdk_property(&self.0, property, Some(&value), ptr::null_mut()) })
    }

    fn label(&self, subtitle: bool) -> Result<Option<CharSequence>> {
        receive_optional(|present, output| unsafe { native_action_mode_sdk_title(&self.0, subtitle, present, output) })
            .map(|text| text.map(|value| unsafe { CharSequence::from_reference(value) }))
    }

    fn inflater(&self, declared: Option<&MenuDeclaration<'_, ConstructorContext>>) -> Result<MenuInflater> {
        receive(|output| unsafe { native_action_mode_sdk_get_inflater(&self.0, declared, output) }).map(MenuInflater::from_owner)
    }
}

fn mode_tag(value: &Reference) -> Result<Option<KeyedTag>> {
    receive_optional(|present, output| unsafe { native_action_mode_sdk_tag(value, false, None, present, output) })
        .map(|tag| tag.map(KeyedTag::from_owner))
}

fn check(error: *mut c_void) -> Result<()> {
    if error.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}

fn receive<T>(read: impl FnOnce(*mut T) -> *mut c_void) -> Result<T> {
    let mut output = MaybeUninit::uninit();
    check(read(output.as_mut_ptr()))?;
    Ok(unsafe { output.assume_init() })
}

fn receive_optional<T>(read: impl FnOnce(&mut bool, *mut T) -> *mut c_void) -> Result<Option<T>> {
    let mut present = false;
    let mut output = MaybeUninit::uninit();
    check(read(&mut present, output.as_mut_ptr()))?;
    Ok(present.then(|| unsafe { output.assume_init() }))
}

extern "C" {
    fn native_view_sdk_start_action_mode(view: &Reference, callback: &abi::Listener,
        present: &mut bool, output: *mut Reference) -> *mut c_void;
    fn native_action_mode_sdk_operation(mode: &Reference, operation: abi::Operation, argument: Option<&Reference>) -> *mut c_void;
    fn native_action_mode_sdk_get_menu(mode: &Reference, output: *mut Reference) -> *mut c_void;
    fn native_action_mode_sdk_property(mode: &Reference, property: abi::Property, new: Option<&i32>, output: *mut i32) -> *mut c_void;
    fn native_action_mode_sdk_title(mode: &Reference, subtitle: bool, present: &mut bool, output: *mut Reference) -> *mut c_void;
    fn native_action_mode_sdk_title_resource(mode: &Reference, subtitle: bool, resource: u32) -> *mut c_void;
    fn native_action_mode_sdk_get_custom_view(mode: &Reference, present: &mut bool, output: *mut ViewObjectResult) -> *mut c_void;
    fn native_action_mode_sdk_get_inflater(mode: &Reference, declared: Option<&MenuDeclaration<'_, ConstructorContext>>, output: *mut Reference) -> *mut c_void;
    fn native_action_mode_sdk_tag(mode: &Reference, replace: bool, tag: Option<&Reference>, present: *mut bool, output: *mut Reference) -> *mut c_void;
}
