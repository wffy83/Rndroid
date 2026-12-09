// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/MenuInflater.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/android/widget/PopupMenu.java
//   Copyright (C) 2010 The Android Open Source Project
// frameworks/base/core/java/com/android/internal/view/menu/MenuItemImpl.java
//   Copyright (C) 2006 The Android Open Source Project

//! The SDK accepts canonical class witnesses before reading a menu payload.
use super::{
    inflater::MenuInflater,
    item::ClickListener,
    popup_menu::DismissListener,
    sdk_abi::{
        CreateContextMenu, ItemCommand, ItemQuery, ItemText, MenuCommand, MenuDeclaration, MenuItemClick, MenuQuery,
        PopupDismiss, Shortcut, ShortcutKey, Titles,
    },
    MenuBuilder, MenuItem, PopupMenu, Result,
};
use crate::{
    native_handler_runtime_owner::OwnerLocalValue,
    native_popup_window::write_popup_forwarder,
    native_spannable::{self, TextRef},
    native_view::{
        acquire_view_reference, constructor_context,
        item_listener_abi::TouchInvoke,
        object_abi::{ConstructorContext, Object},
        object_owner::{check_ui_owner, result as view_result},
        ViewReference,
    },
};
use native_application_abi::{DeclaredReferenceClass, Reference, SharedReference};
use native_color_state_list_client::ColorStateList;
use native_drawable_client::class_abi::DrawableValue;
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::c_void,
    ptr::{self, NonNull},
    sync::Arc,
};

#[path = "declarations_sdk.rs"]
pub(super) mod declarations_sdk;
#[path = "provider_sdk.rs"]
mod provider_sdk;

static POPUP: DeclaredReferenceClass = DeclaredReferenceClass::new();
static MENU: DeclaredReferenceClass = DeclaredReferenceClass::new();
static ITEM: DeclaredReferenceClass = DeclaredReferenceClass::new();
static INFLATER: DeclaredReferenceClass = DeclaredReferenceClass::new();

struct PopupSource {
    /// PopupMenu / shared / keep the original callback owner / last dependent SDK handle drop.
    popup: Arc<PopupMenu>,
    /// Anchor View / shared / keep the original anchor available to the public PopupMenu / same handle lifetime.
    _anchor: Option<ViewReference>,
}

enum SupportOwner {
    Popup(PopupSource),
    ActionMode { _mode: crate::native_toolbar::action_mode::RetainedActionMode },
}

struct Support {
    owner: Option<SupportOwner>,
    _context: SharedReference,
}

struct PopupLease {
    support: Arc<Support>,
}

struct MenuLease {
    menu: Arc<MenuBuilder>,
    _root: Arc<MenuBuilder>,
    parent_item: Option<Arc<MenuItem>>,
    support: Arc<Support>,
}

struct ItemLease {
    item: Arc<MenuItem>,
    menu: Arc<MenuBuilder>,
    _root: Arc<MenuBuilder>,
    support: Arc<Support>,
}

struct InflaterLease {
    inflater: Inflater,
    _context: SharedReference,
    owner: std::thread::ThreadId,
}

enum Inflater {
    Owned(MenuInflater),
    Shared {
        inflater: Arc<MenuInflater>,
        _activity: Option<crate::native_activity::ActivityCallbackReference>,
    },
}

fn decode<T: TryFrom<u32, Error = ()>>(selector: u32) -> Result<T> {
    T::try_from(selector).map_err(|()| native_throwable_sdk::illegal_argument_message(None))
}

fn finish(result: Result<()>) -> *mut c_void {
    result
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

fn class<'a, T>(value: &'a Reference, class: &'static DeclaredReferenceClass) -> Result<&'a T> {
    if !value.has_class(class.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    // The private type-specific callers use the class's only originating issuer below.
    Ok(unsafe { &*value.as_ptr().cast::<T>() })
}

fn popup(value: &Reference) -> Result<&PopupLease> {
    let lease: &PopupLease = class(value, &POPUP)?;
    lease.popup().menu().check_owner()?;
    Ok(lease)
}

impl PopupLease {
    fn popup(&self) -> &Arc<PopupMenu> {
        &self.support.popup_source().expect("PopupMenu issuer").popup
    }
}

fn menu(value: &Reference) -> Result<&MenuLease> {
    let lease: &MenuLease = class(value, &MENU)?;
    lease.menu.check_owner()?;
    Ok(lease)
}

pub(crate) fn menu_from_reference(value: &Reference) -> Result<&MenuBuilder> {
    menu_arc_from_reference(value).map(Arc::as_ref)
}

pub(crate) fn menu_arc_from_reference(value: &Reference) -> Result<&Arc<MenuBuilder>> {
    menu(value).map(|lease| &lease.menu)
}

fn item(value: &Reference) -> Result<&ItemLease> {
    let lease: &ItemLease = class(value, &ITEM)?;
    lease.menu.check_owner()?;
    Ok(lease)
}

pub(crate) fn item_from_reference(value: &Reference) -> Result<&Arc<MenuItem>> {
    item(value).map(|lease| &lease.item)
}

// API: M:android.view.MenuItem#getMenuInfo()
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_context_info(
    input: &Reference, present: *mut bool, output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let info = item(input)?.item.context_menu_info().map(|info| info.export()).transpose()?;
        unsafe { present.write(info.is_some()) };
        if let Some(info) = info {
            unsafe { output.write(info) };
        }
        Ok(())
    })())
}

// API: M:android.view.View#createContextMenu(android.view.ContextMenu)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_create_context_menu(input: &Reference, context_menu: &Reference) -> *mut c_void {
    finish((|| {
        let menu = menu(context_menu)?;
        if !menu.menu.is_context_menu() {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        let view = unsafe { acquire_view_reference(input)? };
        check_ui_owner(view.view())?;
        unsafe { crate::native_view::create_context_menu(&view, &menu.menu) }
    })())
}

// API: M:android.view.View#showContextMenu(), M:android.view.View#showContextMenu(float,float)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_show_context_menu(input: &Reference, point: Option<&[f32; 2]>, output: *mut bool) -> *mut c_void {
    finish((|| {
        let view = unsafe { acquire_view_reference(input)? };
        check_ui_owner(view.view())?;
        let shown = unsafe { view.view().show_context_menu(point.copied())? };
        unsafe { output.write(shown) };
        Ok(())
    })())
}

// API: M:android.view.ViewGroup#showContextMenuForChild(android.view.View), M:android.view.ViewGroup#showContextMenuForChild(android.view.View,float,float)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_show_context_menu_for_child(
    input: &Reference, child: Option<&Reference>, point: Option<&[f32; 2]>, superclass: bool, output: *mut bool,
) -> *mut c_void {
    finish((|| {
        let view = unsafe { acquire_view_reference(input)? };
        check_ui_owner(view.view())?;
        let receiver = view.allocation()?;
        let group = receiver.inherited_group().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let child = child.map(|child| unsafe { acquire_view_reference(child) }).transpose()?;
        if let Some(child) = &child { check_ui_owner(child.view())?; }
        let child = child.as_ref();
        let point = point.copied();
        let shown = if !superclass {
            unsafe { receiver.show_context_menu_for_child(child, point)? }
        } else if let Some(list) = receiver.list_view_superclass() {
            unsafe { list.show_row_context_menu(child, point)? }
        } else {
            unsafe { group.show_context_menu_for_child_super(receiver.as_ref(), child, point)? }
        };
        unsafe { output.write(shown) };
        Ok(())
    })())
}

struct ContextMenuCallback {
    instance: Reference,
    call: unsafe extern "C" fn(*const c_void, &Reference, &Object, Option<&Reference>) -> *mut c_void,
}

// API: M:android.view.View#setOnCreateContextMenuListener(android.view.View.OnCreateContextMenuListener)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_context_menu_listener(input: &Reference, callback: Option<&CreateContextMenu<'_, Object>>) -> *mut c_void {
    finish((|| {
        let view = unsafe { acquire_view_reference(input)? };
        check_ui_owner(view.view())?;
        let callback = callback.map(|callback| {
            let local = OwnerLocalValue::bind(ContextMenuCallback {
                instance: callback.instance.clone(),
                call: callback.call,
            }, None).map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))?;
            let callback: Arc<crate::native_view::ContextMenuListener> = Arc::new(move |menu, view, info| {
                let menu = export_menu(menu.own_reference()?)?;
                let view = view_result(view.clone());
                let info = info.map(|info| info.export()).transpose()?;
                local.with(|listener| {
                    let failure = unsafe { (listener.call)(listener.instance.as_ptr(), &menu, &view, info.as_ref()) };
                    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
                }).map_err(CallbackFailure::new)?
            });
            Ok::<_, CallbackFailure>(callback)
        }).transpose()?;
        unsafe { view.view().set_context_menu_listener(callback) }
    })())
}

/// # Safety
/// The nullable Intent array, callback, output and all canonical SDK references remain live.
// API: M:android.view.Menu#addIntentOptions(int,int,int,android.content.ComponentName,android.content.Intent[],android.content.Intent,int,android.view.MenuItem[])
#[no_mangle]
pub unsafe extern "C" fn native_menu_sdk_add_intent_options(input: &Reference,
    group: i32, id: i32, order: i32, caller: Option<&Reference>, specifics: *const Option<&Reference>,
    specific_count: usize, base: Option<&Reference>, flags: i32, context: *mut c_void,
    receive: Option<unsafe extern "C" fn(*mut c_void, i32, Reference) -> *mut c_void>, output: *mut i32) -> *mut c_void {
    finish((|| {
        let lease = menu(input)?;
        let specifics = (!specifics.is_null()).then(|| std::slice::from_raw_parts(specifics, specific_count));
        let count = lease.menu.add_intent_options(group, id, order, caller, specifics, base, flags, |index, item| {
            if let Some(receive) = receive {
                let owned = item_reference(item, lease.support.clone())?;
                let error = receive(context, index, owned);
                if !error.is_null() { return Err(CallbackFailure::from_owned_handle(error)); }
            }
            Ok(())
        })?;
        output.write(count);
        Ok(())
    })())
}

impl Support {
    fn popup_source(&self) -> Option<&PopupSource> {
        match self.owner.as_ref() {
            Some(SupportOwner::Popup(source)) => Some(source),
            _ => None,
        }
    }

    fn popup_owner(&self) -> Option<std::sync::Weak<PopupMenu>> {
        self.popup_source().map(|source| Arc::downgrade(&source.popup))
    }

    fn for_callback(
        menu: &MenuBuilder,
        owner: Option<&std::sync::Weak<PopupMenu>>,
    ) -> Result<Arc<Self>> {
        if let Some(owner) = owner.and_then(std::sync::Weak::upgrade) {
            let anchor = owner.anchor()?;
            Self::for_popup(owner, anchor)
        } else {
            Self::for_menu(menu)
        }
    }

    fn for_popup(popup: Arc<PopupMenu>, anchor: Option<ViewReference>) -> Result<Arc<Self>> {
        let context = popup.menu().context().retained_context()?;
        Ok(Arc::new(Self {
            owner: Some(SupportOwner::Popup(PopupSource {
                popup,
                _anchor: anchor,
            })),
            _context: context,
        }))
    }

    fn for_menu(menu: &MenuBuilder) -> Result<Arc<Self>> {
        let mode = menu.root()?.action_mode()
            .map(crate::native_toolbar::action_mode::RetainedActionMode::new).transpose()?;
        Ok(Arc::new(Self {
            owner: mode.map(|mode| SupportOwner::ActionMode { _mode: mode }),
            _context: menu.context().retained_context()?,
        }))
    }
}

fn popup_reference(support: Arc<Support>) -> Reference {
    let lease = Arc::new(PopupLease { support });
    unsafe {
        Reference::from_class_parts(
            Arc::into_raw(lease).cast(),
            retain_popup,
            release_popup,
            POPUP.identity(),
        )
    }
}

fn menu_reference(menu: Arc<MenuBuilder>, support: Arc<Support>) -> Result<Reference> {
    let lease = Arc::new(MenuLease {
        _root: menu.root()?,
        parent_item: menu.parent_item(),
        menu,
        support,
    });
    Ok(unsafe {
        Reference::from_class_parts(
            Arc::into_raw(lease).cast(),
            retain_menu,
            release_menu,
            MENU.identity(),
        )
    })
}

pub(crate) fn export_menu(menu: Arc<MenuBuilder>) -> Result<Reference> {
    let support = Support::for_menu(&menu)?;
    menu_reference(menu, support)
}

pub(crate) fn export_item(item: Arc<MenuItem>) -> Result<Reference> {
    let menu = item.menu()?;
    item_reference(item, Support::for_menu(&menu)?)
}

pub(crate) fn export_inflater(context: Arc<dyn crate::native_view::ViewContext>,
    declared: Option<&MenuDeclaration<'_, ConstructorContext>>) -> Result<Reference> {
    let source = context.retained_context()?;
    let inflater = MenuInflater::new(context, declarations_sdk::bind(declared)?);
    Ok(inflater_reference(Inflater::Owned(inflater), source))
}

pub(crate) fn export_bound_inflater(inflater: Arc<MenuInflater>) -> Result<Reference> {
    let source = inflater.context().retained_context()?;
    let activity = inflater.activity_owner().map(|owner| owner.retain()).transpose()?;
    Ok(inflater_reference(Inflater::Shared { inflater, _activity: activity }, source))
}

fn item_reference(item: Arc<MenuItem>, support: Arc<Support>) -> Result<Reference> {
    let menu = item.menu()?;
    let lease = Arc::new(ItemLease {
        _root: menu.root()?,
        item,
        menu,
        support,
    });
    Ok(unsafe {
        Reference::from_class_parts(
            Arc::into_raw(lease).cast(),
            retain_item,
            release_item,
            ITEM.identity(),
        )
    })
}

fn inflater_reference(inflater: Inflater, context: SharedReference) -> Reference {
    let lease = Arc::new(InflaterLease {
        inflater,
        _context: context,
        owner: std::thread::current().id(),
    });
    unsafe {
        Reference::from_class_parts(
            Arc::into_raw(lease).cast(),
            retain_inflater,
            release_inflater,
            INFLATER.identity(),
        )
    }
}

// API: C:android.widget.PopupMenu#<init>(android.content.Context,android.view.View)
unsafe extern "C" fn retain_popup(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<PopupLease>()) };
}
// API: C:android.widget.PopupMenu#<init>(android.content.Context,android.view.View)
unsafe extern "C" fn release_popup(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<PopupLease>()) });
}
// API: M:android.widget.PopupMenu#getMenu(), M:android.view.MenuItem#getSubMenu()
unsafe extern "C" fn retain_menu(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<MenuLease>()) };
}
// API: M:android.widget.PopupMenu#getMenu(), M:android.view.MenuItem#getSubMenu()
unsafe extern "C" fn release_menu(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<MenuLease>()) });
}
// API: M:android.view.Menu#getItem(int)
unsafe extern "C" fn retain_item(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<ItemLease>()) };
}
// API: M:android.view.Menu#getItem(int)
unsafe extern "C" fn release_item(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<ItemLease>()) });
}
// API: C:android.view.MenuInflater#<init>(android.content.Context)
unsafe extern "C" fn retain_inflater(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<InflaterLease>()) };
}
// API: C:android.view.MenuInflater#<init>(android.content.Context)
unsafe extern "C" fn release_inflater(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<InflaterLease>()) });
}

/// # Safety
/// The original Context and optional anchor are valid on their UI owner. The output is writable.
// API: C:android.widget.PopupMenu#<init>(android.content.Context,android.view.View), C:android.widget.PopupMenu#<init>(android.content.Context,android.view.View,int), C:android.widget.PopupMenu#<init>(android.content.Context,android.view.View,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_popup_menu_sdk_new(
    context: &ConstructorContext,
    anchor: Option<&Reference>,
    gravity: i32,
    styled: bool,
    style: u32,
    fallback: u32,
    declared: Option<&MenuDeclaration<'_, ConstructorContext>>,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let arguments = unsafe { constructor_context::arguments(context)? };
        let anchor = anchor
            .map(|value| unsafe { acquire_view_reference(value) })
            .transpose()?;
        if let Some(anchor) = &anchor {
            check_ui_owner(anchor.view())?;
        }
        let popup = unsafe {
            PopupMenu::new(
                arguments.context,
                anchor.as_ref(),
                gravity,
                styled.then_some([style, fallback]),
                declarations_sdk::bind(declared)?,
            )?
        };
        let result = popup_reference(Support::for_popup(popup, anchor)?);
        unsafe { output.write(result) };
        Ok(())
    })())
}

/// # Safety
/// The popup and output remain valid on the actual Looper.
// API: M:android.widget.PopupMenu#getMenu()
#[no_mangle]
pub unsafe extern "C" fn native_popup_menu_sdk_menu(
    input: &Reference,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let lease = popup(input)?;
        let result = menu_reference(lease.popup().menu().clone(), lease.support.clone())?;
        unsafe { output.write(result) };
        Ok(())
    })())
}

/// # Safety
/// The original Context and popup remain valid on the owner.
// API: M:android.widget.PopupMenu#show(), M:android.widget.PopupMenu#dismiss()
#[no_mangle]
pub unsafe extern "C" fn native_popup_menu_sdk_show(
    input: &Reference,
    showing: bool,
) -> *mut c_void {
    finish((|| {
        let popup = popup(input)?.popup();
        if showing {
            unsafe { popup.show() }
        } else {
            unsafe { popup.dismiss() }
        }
    })())
}

/// # Safety
/// The same popup and writable outputs remain valid on the owner.
// API: M:android.widget.PopupMenu#getGravity()
#[no_mangle]
pub unsafe extern "C" fn native_popup_menu_sdk_gravity(
    input: &Reference,
    output: *mut i32,
) -> *mut c_void {
    finish(popup(input).map(|popup| unsafe { output.write(popup.popup().gravity()) }))
}
/// # Safety
/// Same popup and UI Looper.
// API: M:android.widget.PopupMenu#setGravity(int)
#[no_mangle]
pub unsafe extern "C" fn native_popup_menu_sdk_set_gravity(
    input: &Reference,
    gravity: i32,
) -> *mut c_void {
    finish(popup(input).map(|popup| popup.popup().set_gravity(gravity)))
}
/// # Safety
/// Same popup and UI Looper.
// API: M:android.widget.PopupMenu#setForceShowIcon(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_popup_menu_sdk_force_icon(
    input: &Reference,
    force: bool,
) -> *mut c_void {
    finish(popup(input).map(|popup| popup.popup().set_force_show_icon(force)))
}

/// # Safety
/// The Context, resource and target menu stay on their original owner.
// API: M:android.widget.PopupMenu#inflate(int)
#[no_mangle]
pub unsafe extern "C" fn native_popup_menu_sdk_inflate(
    input: &Reference,
    resource: u32,
) -> *mut c_void {
    finish((|| unsafe { popup(input)?.popup().inflate(resource) })())
}

/// # Safety
/// The popup and two outputs stay valid through the original UI operation.
// API: M:android.widget.PopupMenu#getDragToOpenListener()
#[no_mangle]
pub unsafe extern "C" fn native_popup_menu_sdk_drag_listener(
    input: &Reference,
    listener: *mut Reference,
    invoke: *mut TouchInvoke,
    source: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let popup = popup(input)?.popup();
        let anchor = unsafe { popup.prepare_drag_listener()? };
        unsafe {
            write_popup_forwarder(popup.clone(), listener, invoke);
            source.write(anchor.as_reference());
        }
        Ok(())
    })())
}

/// # Safety
/// The original Context and writable result are valid on this owner.
// API: C:android.view.MenuInflater#<init>(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_menu_inflater_sdk_new(
    context: &ConstructorContext,
    declared: Option<&MenuDeclaration<'_, ConstructorContext>>,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let context = unsafe { constructor_context::arguments(context)? }.context;
        let reference = export_inflater(context, declared)?;
        unsafe { output.write(reference) };
        Ok(())
    })())
}

/// # Safety
/// The same PopupMenu and writable result are valid on the current owner.
// API: M:android.widget.PopupMenu#getMenuInflater()
#[no_mangle]
pub unsafe extern "C" fn native_popup_menu_sdk_inflater(
    input: &Reference,
    output: *mut Reference,
) -> *mut c_void {
    finish(popup(input).map(|lease| {
        let result = inflater_reference(
            Inflater::Owned(lease.popup().menu_inflater()), lease.support._context.clone(),
        );
        unsafe { output.write(result) };
    }))
}

/// # Safety
/// The original inflater and any supplied menu are borrowed on their creating owner.
// API: M:android.view.MenuInflater#inflate(int,android.view.Menu)
#[no_mangle]
pub unsafe extern "C" fn native_menu_inflater_sdk_inflate(
    input: &Reference,
    resource: u32,
    target: Option<&Reference>,
) -> *mut c_void {
    finish((|| {
        let inflater: &InflaterLease = class(input, &INFLATER)?;
        if inflater.owner != std::thread::current().id() {
            return Err(CallbackFailure::new(
                native_handler_runtime::LooperError::WrongThread,
            ));
        }
        let target = target.map(menu).transpose()?.map(|lease| lease.menu.as_ref());
        let inflater = match &inflater.inflater {
            Inflater::Owned(inflater) => inflater,
            Inflater::Shared { inflater, .. } => inflater.as_ref(),
        };
        unsafe { inflater.inflate(resource, target) }
    })())
}

fn text(value: Titles<'_>, menu: &MenuBuilder) -> Result<Option<TextRef>> {
    if value.from_resource {
        let units = menu
            .resources
            .text(value.resource)
            .map_err(|error| error.into_callback_failure())?;
        return Ok(Some(native_spannable::PlainText::from_owned(units)));
    }
    value
        .sequence
        .map(native_spannable::sdk::resident_from_reference)
        .transpose()
}

/// # Safety
/// The Menu and same method arguments remain on the owning Looper through insertion.
// API: M:android.view.Menu#add(CharSequence), M:android.view.Menu#add(int), M:android.view.Menu#add(int,int,int,CharSequence), M:android.view.Menu#add(int,int,int,int), M:android.view.Menu#addSubMenu(CharSequence), M:android.view.Menu#addSubMenu(int), M:android.view.Menu#addSubMenu(int,int,int,CharSequence), M:android.view.Menu#addSubMenu(int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_menu_sdk_add(
    input: &Reference,
    group: i32,
    id: i32,
    order: i32,
    title: Titles<'_>,
    submenu: bool,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let lease = menu(input)?;
        let title = text(title, &lease.menu)?;
        let result = if submenu {
            let submenu = unsafe { lease.menu.add_submenu(group, id, order, title)? };
            menu_reference(submenu, lease.support.clone())?
        } else {
            let item = lease.menu.add(group, id, order, title)?;
            item_reference(item, lease.support.clone())?
        };
        unsafe { output.write(result) };
        Ok(())
    })())
}

/// # Safety
/// The menu, original arguments and outputs are valid on their owner.
// API: M:android.view.Menu#getItem(int), M:android.view.Menu#findItem(int), M:android.view.SubMenu#getItem()
#[no_mangle]
pub unsafe extern "C" fn native_menu_sdk_item(
    input: &Reference,
    find: bool,
    parent_item: bool,
    value: i32,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let lease = menu(input)?;
        let item = if parent_item {
            Some(
                lease
                    .parent_item
                    .clone()
                    .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?,
            )
        } else if find {
            lease.menu.find_item(value)
        } else {
            Some(lease.menu.item(value)?)
        };
        let result = item
            .map(|item| item_reference(item, lease.support.clone()))
            .transpose()?;
        unsafe {
            present.write(result.is_some());
            if let Some(result) = result {
                output.write(result);
            }
        }
        Ok(())
    })())
}

/// # Safety
/// The same original Menu and writable output are valid on the UI owner.
// API: M:android.view.Menu#size(), M:android.view.Menu#hasVisibleItems()
#[no_mangle]
pub unsafe extern "C" fn native_menu_sdk_query(
    input: &Reference,
    query: u32,
    output: *mut i32,
) -> *mut c_void {
    finish((|| {
        let menu = &menu(input)?.menu;
        let value = match decode::<MenuQuery>(query)? {
            MenuQuery::Size => menu.size() as i32,
            MenuQuery::HasVisibleItems => i32::from(menu.has_visible_items()?),
        };
        unsafe { output.write(value) };
        Ok(())
    })())
}

/// # Safety
/// The original Menu and its callback sources stay on the UI owner.
// API: M:android.view.Menu#clear(), M:android.view.Menu#close(), M:android.view.Menu#removeItem(int), M:android.view.Menu#removeGroup(int), M:android.view.Menu#setGroupCheckable(int,boolean,boolean), M:android.view.Menu#setGroupVisible(int,boolean), M:android.view.Menu#setGroupEnabled(int,boolean), M:android.view.Menu#setGroupDividerEnabled(boolean), M:android.view.Menu#setQwertyMode(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_menu_sdk_command(
    input: &Reference,
    command: u32,
    id: i32,
    value: bool,
    exclusive: bool,
) -> *mut c_void {
    finish((|| {
        let menu = &menu(input)?.menu;
        match decode::<MenuCommand>(command)? {
            MenuCommand::Clear => menu.clear(),
            MenuCommand::Close => menu.close(true),
            MenuCommand::RemoveItem => menu.remove_item(id),
            MenuCommand::RemoveGroup => menu.remove_group(id),
            MenuCommand::GroupCheckable => menu.set_group_checkable(id, value, exclusive),
            MenuCommand::GroupVisible => menu.set_group_visible(id, value),
            MenuCommand::GroupEnabled => menu.set_group_enabled(id, value),
            MenuCommand::GroupDivider => {
                menu.set_group_divider_enabled(value);
                Ok(())
            }
            MenuCommand::Qwerty => menu.set_qwerty_mode(value),
        }
    })())
}

/// # Safety
/// The original Menu, KeyEvent if supplied, and writable return stay on their owner.
// API: M:android.view.Menu#performIdentifierAction(int,int), M:android.view.Menu#performShortcut(int,android.view.KeyEvent,int), M:android.view.Menu#isShortcutKey(int,android.view.KeyEvent)
#[no_mangle]
pub unsafe extern "C" fn native_menu_sdk_action(
    input: &Reference,
    code: i32,
    flags: i32,
    event: *const c_void,
    identifier: bool,
    query: bool,
    output: *mut bool,
) -> *mut c_void {
    finish((|| {
        let menu = &menu(input)?.menu;
        let handled = if identifier {
            unsafe { menu.perform_identifier_action(code, flags)? }
        } else {
            let event = unsafe { event.cast::<crate::native_key_event::KeyEvent>().as_ref() }
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if query {
                menu.is_shortcut_key(code, event)?
            } else {
                unsafe { menu.perform_shortcut(code, event, flags)? }
            }
        };
        unsafe { output.write(handled) };
        Ok(())
    })())
}

/// # Safety
/// The item and query output remain valid on the owner.
// API: M:android.view.MenuItem#getItemId(), M:android.view.MenuItem#getGroupId(), M:android.view.MenuItem#getOrder(), M:android.view.MenuItem#isVisible(), M:android.view.MenuItem#isEnabled(), M:android.view.MenuItem#isCheckable(), M:android.view.MenuItem#isChecked(), M:android.view.MenuItem#isActionViewExpanded(), M:android.view.MenuItem#hasSubMenu()
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_query(
    input: &Reference,
    query: u32,
    output: *mut i32,
) -> *mut c_void {
    finish((|| {
        let item = &item(input)?.item;
        let value = match decode::<ItemQuery>(query)? {
            ItemQuery::Id => item.id(),
            ItemQuery::Group => item.group(),
            ItemQuery::Order => item.order(),
            ItemQuery::Visible => i32::from(item.is_visible()?),
            ItemQuery::Enabled => i32::from(item.is_enabled()),
            ItemQuery::Checkable => i32::from(item.is_checkable()),
            ItemQuery::Checked => i32::from(item.is_checked()),
            ItemQuery::ActionViewExpanded => i32::from(item.is_action_view_expanded()),
            ItemQuery::HasSubMenu => i32::from(item.has_submenu()),
        };
        unsafe { output.write(value) };
        Ok(())
    })())
}

/// # Safety
/// The item, original callback sources and writable result are live on this owner.
// API: M:android.view.MenuItem#setVisible(boolean), M:android.view.MenuItem#setEnabled(boolean), M:android.view.MenuItem#setCheckable(boolean), M:android.view.MenuItem#setChecked(boolean), M:android.view.MenuItem#setShowAsAction(int), M:android.view.MenuItem#setShowAsActionFlags(int), M:android.view.MenuItem#expandActionView(), M:android.view.MenuItem#collapseActionView()
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_command(
    input: &Reference,
    command: u32,
    value: i32,
    changed: *mut bool,
) -> *mut c_void {
    finish((|| {
        let item = &item(input)?.item;
        let accepted = match decode::<ItemCommand>(command)? {
            ItemCommand::Visible => {
                item.set_visible(value != 0)?;
                true
            }
            ItemCommand::Enabled => {
                item.set_enabled(value != 0)?;
                true
            }
            ItemCommand::Checkable => {
                item.set_checkable(value != 0)?;
                true
            }
            ItemCommand::Checked => {
                item.set_checked(value != 0)?;
                true
            }
            ItemCommand::ShowAsAction => {
                item.set_show_as_action(value as u32)?;
                true
            }
            ItemCommand::ExpandActionView => item.expand_action_view()?,
            ItemCommand::CollapseActionView => item.collapse_action_view()?,
        };
        unsafe { changed.write(accepted) };
        Ok(())
    })())
}

/// # Safety
/// The item and text/output lifetimes are maintained through the synchronous owner operation.
// API: M:android.view.MenuItem#getTitle(), M:android.view.MenuItem#getTitleCondensed(), M:android.view.MenuItem#getContentDescription(), M:android.view.MenuItem#getTooltipText()
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_text(
    input: &Reference,
    field: u32,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let item = &item(input)?.item;
        let text = match decode::<ItemText>(field)? {
            ItemText::Title => item.title(),
            ItemText::CondensedTitle => item.title_condensed(),
            ItemText::ContentDescription => item.content_description(),
            ItemText::Tooltip => item.tooltip_text(),
        };
        unsafe {
            present.write(text.is_some());
            if let Some(text) = text {
                output.write(native_spannable::sdk::reference(text.rooted()));
            }
        }
        Ok(())
    })())
}

/// # Safety
/// The original item and optional CharSequence stay valid on their owner.
// API: M:android.view.MenuItem#setTitle(CharSequence), M:android.view.MenuItem#setTitle(int), M:android.view.MenuItem#setTitleCondensed(CharSequence), M:android.view.MenuItem#setContentDescription(CharSequence), M:android.view.MenuItem#setTooltipText(CharSequence)
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_set_text(
    input: &Reference,
    field: u32,
    value: Titles<'_>,
) -> *mut c_void {
    finish((|| {
        let lease = item(input)?;
        let text = text(value, &lease.menu)?;
        match decode::<ItemText>(field)? {
            ItemText::Title => lease.item.set_title(text),
            ItemText::CondensedTitle => lease.item.set_title_condensed(text),
            ItemText::ContentDescription => lease.item.set_content_description(text),
            ItemText::Tooltip => lease.item.set_tooltip_text(text),
        }
    })())
}

/// # Safety
/// The item and its optional submenu output remain valid on their owner.
// API: M:android.view.MenuItem#getSubMenu(), M:android.view.MenuItem#hasSubMenu()
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_submenu(
    input: &Reference,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let item = item(input)?;
        let submenu = item.item.submenu();
        let result = submenu
            .map(|menu| menu_reference(menu, item.support.clone()))
            .transpose()?;
        unsafe {
            present.write(result.is_some());
            if let Some(result) = result {
                output.write(result);
            }
        }
        Ok(())
    })())
}

/// # Safety
/// The item and writable key result remain valid on the Looper.
// API: M:android.view.MenuItem#getAlphabeticShortcut(), M:android.view.MenuItem#getAlphabeticModifiers(), M:android.view.MenuItem#getNumericShortcut(), M:android.view.MenuItem#getNumericModifiers()
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_shortcut(
    input: &Reference,
    alphabetic: bool,
    output: *mut ShortcutKey,
) -> *mut c_void {
    finish((|| {
        let item = &item(input)?.item;
        let (character, modifiers) = if alphabetic {
            item.alphabetic_shortcut()
        } else {
            item.numeric_shortcut()
        };
        unsafe {
            output.write(ShortcutKey {
                character,
                modifiers,
            })
        };
        Ok(())
    })())
}

/// # Safety
/// This item and its Menu remain live on the current owner.
// API: M:android.view.MenuItem#setAlphabeticShortcut(char), M:android.view.MenuItem#setAlphabeticShortcut(char,int), M:android.view.MenuItem#setNumericShortcut(char), M:android.view.MenuItem#setNumericShortcut(char,int), M:android.view.MenuItem#setShortcut(char,char), M:android.view.MenuItem#setShortcut(char,char,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_set_shortcut(
    input: &Reference,
    kind: u32,
    first: ShortcutKey,
    second: ShortcutKey,
) -> *mut c_void {
    finish((|| {
        let item = &item(input)?.item;
        match decode::<Shortcut>(kind)? {
            Shortcut::Numeric => item.set_numeric_shortcut(first.character, first.modifiers),
            Shortcut::Alphabetic => item.set_alphabetic_shortcut(first.character, first.modifiers),
            Shortcut::Both => item.set_shortcuts(
                (first.character, first.modifiers),
                (second.character, second.modifiers),
            ),
            Shortcut::NumericCharacter => item.set_numeric_shortcut(first.character, item.numeric_shortcut().1),
            Shortcut::AlphabeticCharacter => item.set_alphabetic_shortcut(first.character, item.alphabetic_shortcut().1),
            Shortcut::BothCharacters => item.set_shortcuts(
                (first.character, item.numeric_shortcut().1),
                (second.character, item.alphabetic_shortcut().1),
            ),
        }
    })())
}

/// # Safety
/// Same MenuItem and drawable result live on the original UI owner.
// API: M:android.view.MenuItem#getIcon()
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_icon(
    input: &Reference,
    present: *mut bool,
    output: *mut DrawableValue,
) -> *mut c_void {
    finish((|| {
        let icon = unsafe { item(input)?.item.icon()? };
        unsafe {
            present.write(icon.is_some());
            if let Some(icon) = icon {
                output.write(DrawableValue::from_owner(
                    crate::native_graphics_drawable::sdk::reference(&icon),
                ));
            }
        }
        Ok(())
    })())
}

/// # Safety
/// The issuing original drawable, if present, stays live through the operation.
// API: M:android.view.MenuItem#setIcon(int), M:android.view.MenuItem#setIcon(android.graphics.drawable.Drawable), M:android.view.SubMenu#setIcon(int), M:android.view.SubMenu#setIcon(android.graphics.drawable.Drawable)
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_set_icon(
    input: &Reference,
    icon: Option<&Reference>,
    resource: u32,
) -> *mut c_void {
    finish((|| {
        let icon = unsafe {
            icon.map(|icon| crate::native_graphics_drawable::sdk::acquire(icon))
                .transpose()?
        };
        item(input)?.item.set_icon(icon, resource)
    })())
}

/// # Safety
/// Both original outputs stay writable while the item's View is retained.
// API: M:android.view.MenuItem#getActionView()
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_action_view(
    input: &Reference,
    present: *mut bool,
    output: *mut Object,
) -> *mut c_void {
    finish((|| {
        let view = item(input)?
            .item
            .action_view()?
            .map(|view| view.rooted())
            .transpose()?;
        unsafe {
            present.write(view.is_some());
            if let Some(view) = view {
                output.write(view_result(view));
            }
        }
        Ok(())
    })())
}

/// # Safety
/// The optional View is borrowed from its actual UI owner for replacement.
// API: M:android.view.MenuItem#setActionView(android.view.View), M:android.view.MenuItem#setActionView(int)
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_set_action_view(
    input: &Reference,
    view: Option<&Reference>,
    has_layout: bool,
    resource: u32,
) -> *mut c_void {
    finish((|| {
        let item = &item(input)?.item;
        if has_layout {
            unsafe { item.set_action_layout(resource) }
        } else {
            let view = view
                .map(|view| unsafe { acquire_view_reference(view) })
                .transpose()?;
            if let Some(view) = &view {
                check_ui_owner(view.view())?;
            }
            item.set_action_view(view.as_ref().map(ViewReference::inward_binding))
        }
    })())
}

struct ClickCallback {
    instance: Reference,
    call: unsafe extern "C" fn(*const c_void, &Reference, *mut bool) -> *mut c_void,
}

struct DismissCallback {
    instance: Reference,
    call: unsafe extern "C" fn(*const c_void, &Reference) -> *mut c_void,
}

fn callback_failure(raw: *mut c_void) -> Result<()> {
    if raw.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(raw) })
    }
}

fn install_item_click(
    callback: Option<&MenuItemClick<'_>>,
    owner: Option<std::sync::Weak<PopupMenu>>,
) -> Result<Option<Arc<ClickListener>>> {
    let Some(callback) = callback else {
        return Ok(None);
    };
    let instance = OwnerLocalValue::bind(
        ClickCallback {
            instance: callback.instance.clone(),
            call: callback.call,
        },
        None,
    )
    .map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))?;
    Ok(Some(Arc::new(move |item| {
        let menu = item.menu()?;
        let support = Support::for_callback(&menu, owner.as_ref())?;
        let reference = item_reference(item.clone(), support)?;
        instance
            .with(|callback| {
                let mut handled = false;
                callback_failure(unsafe {
                    (callback.call)(callback.instance.as_ptr(), &reference, &mut handled)
                })?;
                Ok(handled)
            })
            .map_err(CallbackFailure::new)?
    })))
}

pub(crate) fn bind_action_menu_click(callback: Option<&MenuItemClick<'_>>)
    -> Result<Option<Arc<ClickListener>>> {
    install_item_click(callback, None)
}

/// # Safety
/// The original item and optional callback are valid on this Looper.
// API: M:android.view.MenuItem#setOnMenuItemClickListener(android.view.MenuItem.OnMenuItemClickListener)
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_click(
    input: &Reference,
    callback: Option<&MenuItemClick<'_>>,
) -> *mut c_void {
    finish((|| {
        let item = item(input)?;
        item.item
            .set_click_listener(install_item_click(callback, item.support.popup_owner())?);
        Ok(())
    })())
}

/// # Safety
/// The PopupMenu and callback descriptor remain live on the original owner.
// API: M:android.widget.PopupMenu#setOnMenuItemClickListener(android.widget.PopupMenu.OnMenuItemClickListener)
#[no_mangle]
pub unsafe extern "C" fn native_popup_menu_sdk_click(
    input: &Reference,
    callback: Option<&MenuItemClick<'_>>,
) -> *mut c_void {
    finish((|| {
        let popup = popup(input)?;
        popup
            .popup()
            .set_on_item_click(install_item_click(callback, popup.support.popup_owner())?);
        Ok(())
    })())
}

fn install_dismiss(callback: Option<&PopupDismiss<'_>>) -> Result<Option<Arc<DismissListener>>> {
    let Some(callback) = callback else {
        return Ok(None);
    };
    let instance = OwnerLocalValue::bind(
        DismissCallback {
            instance: callback.instance.clone(),
            call: callback.call,
        },
        None,
    )
    .map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))?;
    Ok(Some(Arc::new(move |popup| {
        let support = Support::for_popup(popup.own_reference()?, popup.anchor()?)?;
        let reference = popup_reference(support);
        instance
            .with(|callback| {
                callback_failure(unsafe { (callback.call)(callback.instance.as_ptr(), &reference) })
            })
            .map_err(CallbackFailure::new)?
    })))
}

/// # Safety
/// The PopupMenu and callback descriptor remain live on the original owner.
// API: M:android.widget.PopupMenu#setOnDismissListener(android.widget.PopupMenu.OnDismissListener)
#[no_mangle]
pub unsafe extern "C" fn native_popup_menu_sdk_dismiss(
    input: &Reference,
    callback: Option<&PopupDismiss<'_>>,
) -> *mut c_void {
    finish((|| {
        popup(input)?
            .popup()
            .set_on_dismiss(install_dismiss(callback)?);
        Ok(())
    })())
}

fn submenu(input: &Reference) -> Result<&MenuBuilder> {
    let lease = menu(input)?;
    if lease.parent_item.is_none() && !lease.menu.is_context_menu() {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    Ok(lease.menu.as_ref())
}

/// # Safety
/// The original submenu and its presenter callbacks stay on their owner.
// API: M:android.view.SubMenu#clearHeader(), M:android.view.ContextMenu#clearHeader()
#[no_mangle]
pub unsafe extern "C" fn native_submenu_sdk_clear_header(input: &Reference) -> *mut c_void {
    finish(submenu(input).and_then(MenuBuilder::clear_header))
}

/// # Safety
/// The submenu and supplied optional title remain valid on the owner.
// API: M:android.view.SubMenu#setHeaderTitle(CharSequence), M:android.view.SubMenu#setHeaderTitle(int), M:android.view.ContextMenu#setHeaderTitle(CharSequence), M:android.view.ContextMenu#setHeaderTitle(int)
#[no_mangle]
pub unsafe extern "C" fn native_submenu_sdk_header_title(
    input: &Reference,
    title: Titles<'_>,
) -> *mut c_void {
    finish((|| {
        let submenu = submenu(input)?;
        let title = if title.from_resource {
            // MenuBuilder's header uses Resources.getText, including spans.
            if (title.resource as i32) > 0 {
                Some(unsafe { crate::native_system_resources::resources_text(&submenu.resources, title.resource)? }.resident())
            } else {
                None
            }
        } else {
            text(title, submenu)?
        };
        submenu.set_header_title(title)
    })())
}

/// # Safety
/// Drawable is the original drawable owner. The submenu stays live on its owner.
// API: M:android.view.SubMenu#setHeaderIcon(int), M:android.view.SubMenu#setHeaderIcon(android.graphics.drawable.Drawable), M:android.view.ContextMenu#setHeaderIcon(int), M:android.view.ContextMenu#setHeaderIcon(android.graphics.drawable.Drawable)
#[no_mangle]
pub unsafe extern "C" fn native_submenu_sdk_header_icon(
    input: &Reference,
    icon: Option<&Reference>,
    resource: u32,
    from_resource: bool,
) -> *mut c_void {
    finish((|| {
        let submenu = submenu(input)?;
        let drawable = if from_resource {
            if (resource as i32) > 0 {
                unsafe { submenu.context_drawable(resource)? }
            } else {
                None
            }
        } else {
            unsafe {
                icon.map(|icon| crate::native_graphics_drawable::sdk::acquire(icon))
                    .transpose()?
            }
        };
        submenu.set_header_icon(drawable)
    })())
}

/// # Safety
/// The original submenu and optional View stay live through replacement on their UI owner.
// API: M:android.view.SubMenu#setHeaderView(android.view.View), M:android.view.ContextMenu#setHeaderView(android.view.View)
#[no_mangle]
pub unsafe extern "C" fn native_submenu_sdk_header_view(
    input: &Reference,
    view: Option<&Reference>,
) -> *mut c_void {
    finish((|| {
        let submenu = submenu(input)?;
        let view = view
            .map(|view| unsafe { acquire_view_reference(view) })
            .transpose()?;
        if let Some(view) = &view {
            check_ui_owner(view.view())?;
        }
        submenu.set_header_view(view.as_ref().map(ViewReference::inward_binding))
    })())
}

/// # Safety
/// Original item on its owner with a writable reference output.
// API: M:android.view.MenuItem#getIconTintList()
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_icon_tint(
    input: &Reference,
    output: *mut *mut c_void,
) -> *mut c_void {
    finish(item(input).map(|item| unsafe {
        output.write(
            item.item
                .icon_tint()
                .map_or(ptr::null_mut(), ColorStateList::into_native_handle),
        );
    }))
}

/// # Safety
/// The nullable handle belongs to the original ColorStateList owner.
// API: M:android.view.MenuItem#setIconTintList(android.content.res.ColorStateList)
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_set_icon_tint(
    input: &Reference,
    tint: *const c_void,
) -> *mut c_void {
    finish((|| {
        let tint = NonNull::new(tint.cast_mut())
            .map(|tint| unsafe { ColorStateList::from_borrowed_handle(tint) });
        item(input)?.item.set_icon_tint(tint)
    })())
}

/// # Safety
/// The original MenuItem and writable output remain valid on the owner.
// API: M:android.view.MenuItem#getIconTintMode(), M:android.view.MenuItem#getIconTintBlendMode()
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_icon_tint_mode(
    input: &Reference,
    present: *mut bool,
    output: *mut i32,
) -> *mut c_void {
    finish(item(input).map(|item| unsafe {
        let mode = item.item.icon_tint_mode();
        present.write(mode.is_some());
        if let Some(mode) = mode {
            output.write(mode);
        }
    }))
}

/// # Safety
/// The original MenuItem remains valid on its owner through tint replacement.
// API: M:android.view.MenuItem#setIconTintMode(android.graphics.PorterDuff.Mode), M:android.view.MenuItem#setIconTintBlendMode(android.graphics.BlendMode)
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_set_icon_tint_mode(
    input: &Reference,
    mode: i32,
    present: bool,
    blend_mode: bool,
) -> *mut c_void {
    finish((|| {
        let item = &item(input)?.item;
        let mode = present.then_some(mode);
        // MenuItem's default BlendMode method calls setIconTintMode only for
        // modes with a PorterDuff equivalent. Both enum encodings use nativeInt.
        let has_porter_duff = mode.is_some_and(|mode| (0..=17).contains(&mode));
        if blend_mode && !has_porter_duff {
            return Ok(());
        }
        if present && !has_porter_duff {
            return Err(native_throwable_sdk::illegal_argument_message(None));
        }
        item.set_icon_tint_mode(mode)
    })())
}

/// # Safety
/// The original item stays alive on its owner and outputs are writable.
// API: M:android.view.MenuItem#getIntent()
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_intent(
    input: &Reference,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    finish(item(input).map(|lease| {
        let intent = lease.item.intent();
        unsafe {
            present.write(intent.is_some());
            if let Some(intent) = intent {
                output.write(intent.into_reference());
            }
        }
    }))
}

/// # Safety
/// The original item and optional canonical Intent are valid on the owner.
// API: M:android.view.MenuItem#setIntent(android.content.Intent)
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_set_intent(
    input: &Reference,
    intent: Option<&Reference>,
) -> *mut c_void {
    finish((|| {
        let lease = item(input)?;
        let intent = intent
            .map(|intent| {
                let _original = unsafe { crate::native_intent_sdk_owner::original(intent)? };
                Ok::<_, CallbackFailure>(unsafe { SharedReference::from_owned(intent.clone()) })
            })
            .transpose()?;
        lease.item.set_intent(intent);
        Ok(())
    })())
}
