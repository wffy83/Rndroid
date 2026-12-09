// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/ActionMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! ActionMode SDK operations on the original mode's UI owner.
use super::{abi::{Event, Listener, Operation, Property}, Callback, Result, RetainedActionMode, StandaloneActionMode};
use crate::native_handler_runtime_owner::OwnerLocalValue;
use crate::native_menu::{export_item, export_menu, item_from_reference, menu_arc_from_reference, MenuBuilder, MenuItem};
use crate::native_view::{
    acquire_view_reference, object_abi::{ConstructorContext, Object},
    object_owner::{check_ui_owner, result as view_result}, ViewReference,
};
use native_application_abi::{DeclaredReferenceClass, Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr, sync::{Arc, Weak}};

static ACTION_MODE: DeclaredReferenceClass = DeclaredReferenceClass::new();
static ACTION_MODE_MEMBER: DeclaredReferenceClass = DeclaredReferenceClass::new();

struct WindowCallbackLease {
    callback: Arc<dyn Callback>,
    owner: std::thread::ThreadId,
}

pub(crate) fn export_window_callback(callback: Arc<dyn Callback>) -> Listener {
    let lease = Arc::new(WindowCallbackLease { callback, owner: std::thread::current().id() });
    let instance = unsafe { Reference::from_raw_parts(Arc::into_raw(lease).cast(),
        retain_window_callback, release_window_callback) };
    Listener { instance, invoke: invoke_window_callback }
}

// API: M:android.app.Activity#onWindowStartingActionMode(android.view.ActionMode.Callback,int)
unsafe extern "C" fn retain_window_callback(value: *const c_void) {
    Arc::increment_strong_count(value.cast::<WindowCallbackLease>());
}

// API: M:android.app.Activity#onWindowStartingActionMode(android.view.ActionMode.Callback,int)
unsafe extern "C" fn release_window_callback(value: *const c_void) {
    drop(Arc::from_raw(value.cast::<WindowCallbackLease>()));
}

// API: M:android.view.ActionMode.Callback#onCreateActionMode(android.view.ActionMode,android.view.Menu), M:android.view.ActionMode.Callback#onPrepareActionMode(android.view.ActionMode,android.view.Menu), M:android.view.ActionMode.Callback#onActionItemClicked(android.view.ActionMode,android.view.MenuItem), M:android.view.ActionMode.Callback#onDestroyActionMode(android.view.ActionMode)
unsafe extern "C" fn invoke_window_callback(value: *const c_void, event: Event, mode: Option<&Reference>,
    argument: Option<&Reference>, _position: i32, _id: i64, _checked: bool, handled: &mut bool,
) -> *mut c_void {
    finish((|| {
        let lease = &*value.cast::<WindowCallbackLease>();
        if lease.owner != std::thread::current().id() {
            return Err(CallbackFailure::new(native_handler_runtime::LooperError::WrongThread));
        }
        let mode = receive(mode.ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let argument = || argument.ok_or_else(native_throwable_sdk::null_pointer_failure);
        *handled = match event {
            Event::Create => lease.callback.create(&mode, menu_arc_from_reference(argument()?)?)?,
            Event::Prepare => lease.callback.prepare(&mode, menu_arc_from_reference(argument()?)?)?,
            Event::ItemClicked => lease.callback.item_clicked(&mode, item_from_reference(argument()?)?)?,
            Event::Destroy => {
                lease.callback.destroy(&mode)?;
                false
            }
            Event::CheckedChanged => return Err(native_throwable_sdk::illegal_argument_message(None)),
        };
        Ok(())
    })())
}

pub(crate) struct AppActionModeCallback(OwnerLocalValue<Listener>);

impl AppActionModeCallback {
    pub(crate) fn bind(listener: &Listener) -> Result<Arc<Self>> {
        if listener.instance.as_ptr().is_null() {
            return Err(native_throwable_sdk::null_pointer_failure());
        }
        let listener = Listener { instance: listener.instance.clone(), invoke: listener.invoke };
        let local = OwnerLocalValue::bind(listener, None)
            .map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))?;
        Ok(Arc::new(Self(local)))
    }

    fn invoke(&self, event: Event, mode: Option<&Arc<StandaloneActionMode>>,
        argument: Option<&Reference>, position: i32, id: i64, checked: bool) -> Result<bool> {
        let mode = mode.map(export).transpose()?;
        self.0.with(|callback| {
            let mut handled = false;
            let failure = unsafe {
                (callback.invoke)(callback.instance.as_ptr(), event, mode.as_ref(), argument,
                    position, id, checked, &mut handled)
            };
            if failure.is_null() { Ok(handled) }
            else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
        }).map_err(CallbackFailure::new)?
    }

    pub(crate) fn checked_changed(&self, mode: Option<&Arc<StandaloneActionMode>>,
        position: i32, id: i64, checked: bool) -> Result<()> {
        self.invoke(Event::CheckedChanged, mode, None, position, id, checked).map(|_| ())
    }
}

impl Callback for AppActionModeCallback {
    unsafe fn create(&self, mode: &Arc<StandaloneActionMode>, menu: &Arc<MenuBuilder>) -> Result<bool> {
        self.invoke(Event::Create, Some(mode), Some(&export_menu(menu.clone())?), 0, 0, false)
    }

    unsafe fn prepare(&self, mode: &Arc<StandaloneActionMode>, menu: &Arc<MenuBuilder>) -> Result<bool> {
        self.invoke(Event::Prepare, Some(mode), Some(&export_menu(menu.clone())?), 0, 0, false)
    }

    unsafe fn item_clicked(&self, mode: &Arc<StandaloneActionMode>, item: &Arc<MenuItem>) -> Result<bool> {
        self.invoke(Event::ItemClicked, Some(mode), Some(&export_item(item.clone())?), 0, 0, false)
    }

    unsafe fn destroy(&self, mode: &Arc<StandaloneActionMode>) -> Result<()> {
        self.invoke(Event::Destroy, Some(mode), None, 0, 0, false).map(|_| ())
    }
}

/// # Safety
/// The View and callback remain live on the View's owning Looper. On success,
/// presence is writable and output is writable when a mode was created.
// API: M:android.view.View#startActionMode(android.view.ActionMode.Callback)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_start_action_mode(
    view: &Reference, callback: &Listener, present: &mut bool, output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let view = unsafe { acquire_view_reference(view)? };
        check_ui_owner(view.view())?;
        let allocation = view.allocation()?;
        let callback = AppActionModeCallback::bind(callback)?;
        let mode = unsafe { allocation.start_primary_action_mode_for_child(&view, callback)? };
        *present = mode.is_some();
        if let Some(mode) = mode { unsafe { output.write(export(&mode)?) }; }
        Ok(())
    })())
}

struct ModeLease {
    retained: RetainedActionMode,
    _context: SharedReference,
}

// API: M:android.view.ActionMode#finish()
unsafe extern "C" fn retain(value: *const c_void) {
    Arc::increment_strong_count(value.cast::<ModeLease>());
}

// API: M:android.view.ActionMode#finish()
unsafe extern "C" fn release(value: *const c_void) {
    drop(Arc::from_raw(value.cast::<ModeLease>()));
}

pub(crate) fn export(mode: &Arc<StandaloneActionMode>) -> Result<Reference> {
    // Only APP references retain the source. DecorView's active mode must not retain its Activity.
    let lease = Arc::new(ModeLease {
        retained: RetainedActionMode::new(mode.clone())?,
        _context: mode.context_view.context()?.retained_context()?,
    });
    Ok(unsafe { Reference::from_class_parts(Arc::into_raw(lease).cast(), retain, release,
        ACTION_MODE.identity()) })
}

// API: M:android.app.Activity#onActionModeStarted(android.view.ActionMode)
unsafe extern "C" fn retain_member(value: *const c_void) {
    // Borrow the issued weak count and give the cloned Reference a count of its own.
    let member = std::mem::ManuallyDrop::new(Weak::from_raw(value.cast::<StandaloneActionMode>()));
    let _ = Weak::into_raw(Weak::clone(&member));
}

// API: M:android.app.Activity#onActionModeStarted(android.view.ActionMode)
unsafe extern "C" fn release_member(value: *const c_void) {
    drop(Weak::from_raw(value.cast::<StandaloneActionMode>()));
}

pub(crate) fn export_member(mode: &Arc<StandaloneActionMode>) -> Reference {
    let member = Weak::into_raw(Arc::downgrade(mode));
    unsafe { Reference::from_class_parts(member.cast(), retain_member, release_member,
        ACTION_MODE_MEMBER.identity()) }
}

pub(crate) fn receive(value: &Reference) -> Result<Arc<StandaloneActionMode>> {
    if !value.has_class(ACTION_MODE.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    let mode = &unsafe { &*value.as_ptr().cast::<ModeLease>() }.retained.mode;
    mode.check_owner()?;
    Ok(mode.clone())
}

fn receive_live(value: &Reference) -> Result<Option<Arc<StandaloneActionMode>>> {
    if !value.has_class(ACTION_MODE_MEMBER.identity()) {
        return receive(value).map(Some);
    }
    let member = unsafe { std::mem::ManuallyDrop::new(Weak::from_raw(value.as_ptr().cast::<StandaloneActionMode>())) };
    let mode = member.upgrade();
    if let Some(mode) = mode.as_ref() { mode.check_owner()?; }
    Ok(mode)
}

// API: M:android.view.ActionMode#finish(), M:android.view.ActionMode#invalidate(), M:android.view.ActionMode#setTitle(CharSequence), M:android.view.ActionMode#setSubtitle(CharSequence), M:android.view.ActionMode#setCustomView(android.view.View)
#[no_mangle]
pub unsafe extern "C" fn native_action_mode_sdk_operation(value: &Reference, operation: Operation,
    argument: Option<&Reference>) -> *mut c_void {
    finish((|| {
        match operation {
            Operation::Finish => {
                if let Some(mode) = receive_live(value)? { mode.finish()?; }
                Ok(())
            }
            Operation::Invalidate => receive(value)?.invalidate(),
            Operation::Title | Operation::Subtitle => receive(value)?.context_view.set_title(argument
                .map(crate::native_spannable::sdk::resident_from_reference).transpose()?,
                matches!(operation, Operation::Subtitle)),
            Operation::CustomView => {
                let mode = receive(value)?;
                let view = argument.map(|value| ViewReference::from_borrowed_reference(value)
                    .ok_or_else(|| native_throwable_sdk::class_cast_message(None))).transpose()?;
                if let Some(view) = &view { check_ui_owner(view.view())?; }
                mode.set_custom_view(view.as_ref())
            }
        }
    })())
}

// API: M:android.view.ActionMode#getMenu()
#[no_mangle]
pub unsafe extern "C" fn native_action_mode_sdk_get_menu(value: &Reference, output: &mut std::mem::MaybeUninit<Reference>) -> *mut c_void {
    finish((|| {
        output.write(crate::native_menu::export_menu(receive(value)?.menu.clone())?);
        Ok(())
    })())
}

// API: M:android.view.ActionMode#setTitleOptionalHint(boolean), M:android.view.ActionMode#getTitleOptionalHint(), M:android.view.ActionMode#isTitleOptional(), M:android.view.ActionMode#setType(int), M:android.view.ActionMode#getType()
#[no_mangle]
pub unsafe extern "C" fn native_action_mode_sdk_property(value: &Reference, property: Property,
    new: Option<&i32>, output: *mut i32) -> *mut c_void {
    finish((|| {
        let mode = receive(value)?;
        if let Some(new) = new {
            match property {
                Property::TitleOptionalHint => mode.set_title_optional_hint(*new != 0)?,
                Property::Type => mode.fields().mode_type = *new,
                _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
            }
        } else {
            output.write(match property {
                Property::TitleOptionalHint => i32::from(mode.fields().title_optional_hint),
                Property::TitleOptional => i32::from(mode.context_view.title_optional()),
                Property::Type => mode.mode_type(),
            });
        }
        Ok(())
    })())
}

// API: M:android.view.ActionMode#setTitle(int), M:android.view.ActionMode#setSubtitle(int)
#[no_mangle]
pub unsafe extern "C" fn native_action_mode_sdk_title_resource(value: &Reference, subtitle: bool,
    resource: u32) -> *mut c_void {
    finish(receive(value).and_then(|mode| mode.set_title_resource(subtitle, resource)))
}

// API: M:android.view.ActionMode#getCustomView()
#[no_mangle]
pub unsafe extern "C" fn native_action_mode_sdk_get_custom_view(value: &Reference,
    present: &mut bool, output: *mut Object) -> *mut c_void {
    finish((|| {
        let view = receive(value)?.custom_view()?;
        *present = view.is_some();
        if let Some(view) = view { output.write(view_result(view)); }
        Ok(())
    })())
}

// API: M:android.view.ActionMode#getMenuInflater()
#[no_mangle]
pub unsafe extern "C" fn native_action_mode_sdk_get_inflater(value: &Reference,
    declared: Option<&crate::native_menu::MenuDeclaration<'_, ConstructorContext>>,
    output: *mut Reference) -> *mut c_void {
    finish((|| {
        output.write(crate::native_menu::export_inflater(receive(value)?.context_view.context()?, declared)?);
        Ok(())
    })())
}

// API: M:android.view.ActionMode#getTag(), M:android.view.ActionMode#setTag(Object)
#[no_mangle]
pub unsafe extern "C" fn native_action_mode_sdk_tag(value: &Reference, replace: bool,
    tag: Option<&Reference>, present: *mut bool, output: *mut Reference) -> *mut c_void {
    finish((|| {
        if replace { return receive(value)?.set_tag(tag); }
        let tag = match receive_live(value)? {
            Some(mode) => mode.tag()?,
            None => None,
        };
        present.write(tag.is_some());
        if let Some(tag) = tag { output.write(tag); }
        Ok(())
    })())
}

// API: M:android.view.ActionMode#getTitle(), M:android.view.ActionMode#getSubtitle()
#[no_mangle]
pub unsafe extern "C" fn native_action_mode_sdk_title(value: &Reference, subtitle: bool,
    present: &mut bool, output: *mut Reference) -> *mut c_void {
    finish((|| {
        let mode = receive(value)?;
        let text = mode.context_view.title(subtitle);
        *present = text.is_some();
        if let Some(text) = text { output.write(crate::native_spannable::sdk::reference(text.rooted())); }
        Ok(())
    })())
}

fn finish(result: Result<()>) -> *mut c_void {
    result.err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}
