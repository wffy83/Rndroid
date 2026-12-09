// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/ActionProvider.java
//   Copyright (C) 2011 The Android Open Source Project

//! APP ActionProvider methods and listeners for the original menu item owner.
use super::super::{
    item::ActionExpandListener,
    provider::{ActionProvider, Operations, VisibilityListener},
    sdk_abi::{
        ActionExpand, ActionProviderCalls, ActionProviderDeclaration, ActionVisibility, ItemInvoke,
        ProviderQuery,
    },
    MenuBuilder, MenuItem,
};
use super::{
    acquire_view_reference, callback_failure, check_ui_owner, class, constructor_context, decode,
    finish, item, item_reference, menu, menu_reference, view_result, CallbackFailure,
    ConstructorContext, DeclaredReferenceClass, ItemLease, Object, OwnerLocalValue, Reference,
    Result, Support,
};
use std::{ffi::c_void, mem::MaybeUninit, sync::Arc};

static PROVIDER: DeclaredReferenceClass = DeclaredReferenceClass::new();

fn provider(input: &Reference) -> Result<&ActionProvider> {
    let provider: &ActionProvider = class(input, &PROVIDER)?;
    provider.check_owner()?;
    Ok(provider)
}

pub(super) fn acquire(input: &Reference) -> Result<Arc<ActionProvider>> {
    let pointer = std::ptr::from_ref(provider(input)?);
    Ok(unsafe {
        Arc::increment_strong_count(pointer);
        Arc::from_raw(pointer)
    })
}

fn reference(provider: Arc<ActionProvider>) -> Reference {
    unsafe {
        Reference::from_class_parts(
            Arc::into_raw(provider).cast(),
            retain,
            release,
            PROVIDER.identity(),
        )
    }
}

// API: C:android.view.ActionProvider#<init>(android.content.Context)
unsafe extern "C" fn retain(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<ActionProvider>()) };
}
// API: C:android.view.ActionProvider#<init>(android.content.Context)
unsafe extern "C" fn release(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<ActionProvider>()) });
}

struct AppCalls {
    instance: Reference,
    calls: ActionProviderCalls,
}

struct AppProvider(OwnerLocalValue<AppCalls>);

fn wrong_thread() -> CallbackFailure {
    CallbackFailure::new(native_handler_runtime::LooperError::WrongThread)
}

impl AppProvider {
    fn query(&self, option: ProviderQuery) -> Result<bool> {
        self.0
            .with(|calls| {
                let mut output = false;
                callback_failure(unsafe {
                    (calls.calls.query)(calls.instance.as_ptr(), option as u32, &mut output)
                })?;
                Ok(output)
            })
            .map_err(CallbackFailure::new)?
    }
}

impl Operations for AppProvider {
    fn create_view(
        &self,
        item: Option<&Arc<MenuItem>>,
    ) -> Result<Option<crate::native_view::ViewBinding>> {
        let item = item
            .map(|item| {
                let menu = item.menu()?;
                item_reference(item.clone(), Support::for_menu(&menu)?)
            })
            .transpose()?;
        let reference = self
            .0
            .with(|calls| {
                let mut present = false;
                let mut output = MaybeUninit::uninit();
                callback_failure(unsafe {
                    (calls.calls.action_view)(
                        calls.instance.as_ptr(),
                        item.as_ref(),
                        &mut present,
                        output.as_mut_ptr(),
                    )
                })?;
                Ok::<_, CallbackFailure>(present.then(|| unsafe { output.assume_init() }))
            })
            .map_err(CallbackFailure::new)??;
        reference
            .map(|reference| {
                let view = unsafe { acquire_view_reference(&reference)? };
                check_ui_owner(view.view())?;
                Ok(view.inward_binding())
            })
            .transpose()
    }

    fn perform_default_action(&self) -> Result<bool> {
        self.query(ProviderQuery::PerformDefaultAction)
    }

    fn has_submenu(&self) -> Result<bool> {
        self.query(ProviderQuery::HasSubMenu)
    }

    fn prepare_submenu(&self, submenu: &Arc<MenuBuilder>) -> Result<()> {
        let reference = menu_reference(submenu.clone(), Support::for_menu(submenu)?)?;
        self.0
            .with(|calls| {
                callback_failure(unsafe {
                    (calls.calls.prepare_submenu)(calls.instance.as_ptr(), &reference)
                })
            })
            .map_err(CallbackFailure::new)?
    }

    fn overrides_item_visibility(&self) -> Result<bool> {
        self.query(ProviderQuery::OverridesVisibility)
    }

    fn is_visible(&self) -> Result<bool> {
        self.query(ProviderQuery::IsVisible)
    }
}

/// # Safety
/// All inputs stay live on the acting Looper and output is writable.
// API: C:android.view.ActionProvider#<init>(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_action_provider_sdk_new(
    context: &ConstructorContext,
    declaration: &ActionProviderDeclaration<'_>,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let _context = unsafe { constructor_context::arguments(context)? };
        let calls = OwnerLocalValue::bind(
            AppCalls {
                instance: declaration.instance.clone(),
                calls: declaration.calls,
            },
            None,
        )
        .map_err(|_| wrong_thread())?;
        let provider = ActionProvider::new(Box::new(AppProvider(calls)));
        unsafe { output.write(reference(provider)) };
        Ok(())
    })())
}

/// # Safety
/// Provider and output stay valid on the owner.
// API: M:android.view.ActionProvider#overridesItemVisibility(), M:android.view.ActionProvider#isVisible(), M:android.view.ActionProvider#hasSubMenu(), M:android.view.ActionProvider#onPerformDefaultAction()
#[no_mangle]
pub unsafe extern "C" fn native_action_provider_sdk_query(
    input: &Reference,
    query: u32,
    output: *mut bool,
) -> *mut c_void {
    finish((|| {
        let provider = provider(input)?;
        let value = match decode::<ProviderQuery>(query)? {
            ProviderQuery::OverridesVisibility => provider.overrides_item_visibility()?,
            ProviderQuery::IsVisible => provider.is_visible()?,
            ProviderQuery::HasSubMenu => provider.has_submenu()?,
            ProviderQuery::PerformDefaultAction => provider.perform_default_action()?,
        };
        unsafe { output.write(value) };
        Ok(())
    })())
}

/// # Safety
/// Provider, optional item and output stay valid on the owner.
// API: M:android.view.ActionProvider#onCreateActionView(), M:android.view.ActionProvider#onCreateActionView(android.view.MenuItem)
#[no_mangle]
pub unsafe extern "C" fn native_action_provider_sdk_view(
    input: &Reference,
    for_item: Option<&Reference>,
    present: *mut bool,
    output: *mut Object,
) -> *mut c_void {
    finish((|| {
        let item = for_item.map(item).transpose()?;
        let view = provider(input)?
            .create_action_view(item.map(|item| &item.item))?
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
/// Original provider and submenu are borrowed on their owner.
// API: M:android.view.ActionProvider#onPrepareSubMenu(android.view.SubMenu)
#[no_mangle]
pub unsafe extern "C" fn native_action_provider_sdk_prepare(
    input: &Reference,
    submenu: &Reference,
) -> *mut c_void {
    finish((|| {
        let submenu = menu(submenu)?;
        if submenu.parent_item.is_none() {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        provider(input)?.prepare_submenu(&submenu.menu)
    })())
}

/// # Safety
/// Provider remains live on its own Looper through listener dispatch.
// API: M:android.view.ActionProvider#refreshVisibility()
#[no_mangle]
pub unsafe extern "C" fn native_action_provider_sdk_refresh(input: &Reference) -> *mut c_void {
    finish(provider(input).and_then(ActionProvider::refresh_visibility))
}

struct VisibilityCallback {
    instance: Reference,
    changed: unsafe extern "C" fn(*const c_void, bool) -> *mut c_void,
}

fn visibility(listener: &ActionVisibility<'_>) -> Result<Arc<VisibilityListener>> {
    let listener = OwnerLocalValue::bind(
        VisibilityCallback {
            instance: listener.instance.clone(),
            changed: listener.changed,
        },
        None,
    )
    .map_err(|_| wrong_thread())?;
    Ok(Arc::new(move |visible| {
        listener
            .with(|listener| {
                callback_failure(unsafe { (listener.changed)(listener.instance.as_ptr(), visible) })
            })
            .map_err(CallbackFailure::new)?
    }))
}

/// # Safety
/// Both the owner and optional callback descriptor remain valid during installation.
// API: M:android.view.ActionProvider#setVisibilityListener(android.view.ActionProvider.VisibilityListener)
#[no_mangle]
pub unsafe extern "C" fn native_action_provider_sdk_visibility_listener(
    input: &Reference,
    listener: Option<&ActionVisibility<'_>>,
) -> *mut c_void {
    finish((|| {
        let owner = provider(input)?;
        owner.set_visibility_listener(listener.map(visibility).transpose()?);
        Ok(())
    })())
}

/// # Safety
/// The item, optional provider and result stay valid on the acting owner.
// API: M:android.view.MenuItem#getActionProvider()
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_provider(
    input: &Reference,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    finish(item(input).map(|item| {
        let provider = item.item.action_provider();
        unsafe {
            present.write(provider.is_some());
            if let Some(provider) = provider {
                output.write(reference(provider));
            }
        }
    }))
}

/// # Safety
/// Both original handles stay live on the same owner.
// API: M:android.view.MenuItem#setActionProvider(android.view.ActionProvider)
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_set_provider(
    input: &Reference,
    provider: Option<&Reference>,
) -> *mut c_void {
    finish((|| {
        item(input)?
            .item
            .set_action_provider(provider.map(acquire).transpose()?)
    })())
}

struct ExpandCallbacks {
    instance: Reference,
    expand: ItemInvoke,
    collapse: ItemInvoke,
}

struct ExpandListener {
    callback: OwnerLocalValue<ExpandCallbacks>,
    popup: Option<std::sync::Weak<super::PopupMenu>>,
}

impl ExpandListener {
    fn add_to(
        item: &ItemLease,
        callbacks: &ActionExpand<'_>,
    ) -> Result<Arc<dyn ActionExpandListener>> {
        let callback = OwnerLocalValue::bind(
            ExpandCallbacks {
                instance: callbacks.instance.clone(),
                expand: callbacks.expand,
                collapse: callbacks.collapse,
            },
            None,
        )
        .map_err(|_| wrong_thread())?;
        Ok(Arc::new(Self {
            callback,
            popup: item.support.popup_owner(),
        }))
    }

    fn invoke(&self, item: &Arc<MenuItem>, expanding: bool) -> Result<bool> {
        let menu = item.menu()?;
        let item = item_reference(
            item.clone(),
            Support::for_callback(&menu, self.popup.as_ref())?,
        )?;
        self.callback
            .with(|callback| {
                let call = if expanding {
                    callback.expand
                } else {
                    callback.collapse
                };
                let mut accepted = false;
                callback_failure(unsafe {
                    call(callback.instance.as_ptr(), &item, &mut accepted)
                })?;
                Ok(accepted)
            })
            .map_err(CallbackFailure::new)?
    }
}

impl ActionExpandListener for ExpandListener {
    fn expand(&self, item: &Arc<MenuItem>) -> Result<bool> {
        self.invoke(item, true)
    }

    fn collapse(&self, item: &Arc<MenuItem>) -> Result<bool> {
        self.invoke(item, false)
    }
}

/// # Safety
/// The item and optional callback descriptor remain valid on the original owner.
// API: M:android.view.MenuItem#setOnActionExpandListener(android.view.MenuItem.OnActionExpandListener)
#[no_mangle]
pub unsafe extern "C" fn native_menu_item_sdk_action_expand_listener(
    input: &Reference,
    listener: Option<&ActionExpand<'_>>,
) -> *mut c_void {
    finish((|| {
        let item = item(input)?;
        let listener = listener
            .map(|listener| ExpandListener::add_to(item, listener))
            .transpose()?;
        item.item.set_action_expand_listener(listener);
        Ok(())
    })())
}
