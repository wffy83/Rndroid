// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AccountManager's Android API projection. Listener maps/dispatch stay in the
//! Account owner; ContextImpl contributes only its original cached manager view.
use super::super::{NativeApplicationContext, NativeContextAccountManager};
use native_account_sdk::{ListenerDispatch, OptionalAccountType};
use native_application_abi::Reference;
use native_handler_runtime::{CallbackFailure, Handler};
use std::{ffi::c_void, mem::size_of, sync::Arc};

struct Listener {
    dispatch: ListenerDispatch,
    // LAST: resident Frame releases the callback, then the actual Provider,
    // and only after both APP release callbacks return, its independent code root.
    _sources: ListenerSources,
}
struct ListenerSources {
    _target: Option<native_application_abi::SharedReference>,
    _code: Option<native_application_abi::SharedReference>,
}
impl crate::native_account_client::AccountsUpdateListener for Listener {
    fn identity(&self) -> usize {
        self.dispatch.object.as_ptr() as usize
    }
    fn identity_hash_code(&self) -> i32 {
        self.dispatch.identity_hash_code
    }
    fn on_accounts_updated(
        &self,
        accounts: &[Arc<crate::native_account_client::AccountObject>],
    ) -> Result<(), CallbackFailure> {
        // The callback owns a distinct array of retentions of these SAME Account
        // allocations. No Account name/type/value copy or foreign Rust ABI crosses.
        let values = accounts
            .iter()
            .map(|value| {
                crate::native_account_framework_values::account_object::into_handle(value.clone())
            })
            .collect::<Vec<_>>();
        let failure = unsafe {
            (self.dispatch.updated)(self.dispatch.object.as_ptr(), values.as_ptr(), values.len())
        };
        if failure.is_null() {
            Ok(())
        } else {
            let original = unsafe { CallbackFailure::from_owned_handle(failure) };
            Err(original)
        }
    }
}

// API: M:android.content.Context#getSystemService(String)
unsafe extern "C" fn retain_manager(value: *const c_void) {
    Arc::increment_strong_count(value.cast::<NativeContextAccountManager>());
}
// API: M:android.content.Context#getSystemService(String)
unsafe extern "C" fn release_manager(value: *const c_void) {
    drop(Arc::from_raw(value.cast::<NativeContextAccountManager>()));
}
/// Original getSystemService at the same Context cache/issuer.
/// # Safety
/// Context is its real Framework SDK payload, and outputs are writable until return.
// API: M:android.content.Context#getSystemService(String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_account_manager(
    context: *const c_void,
    output: *mut Reference,
    present: *mut bool,
) -> *mut c_void {
    let result = (*context.cast::<NativeApplicationContext>())
        .account_manager()
        .map_err(native_binder_death::failure::status_to_callback_failure);
    match result {
        Ok(manager) => {
            present.write(manager.is_some());
            if let Some(manager) = manager {
                output.write(unsafe { Reference::from_raw_parts(
                    Arc::into_raw(Arc::new(manager)).cast(),
                    retain_manager,
                    release_manager,
                ) });
            }
            std::ptr::null_mut()
        }
        Err(original) => original.into_owned_handle(),
    }
}

/// Original getAccounts; callback consumes one retention per Account element.
/// # Safety
/// Manager is this issuer's live object; collector is synchronous and does not unwind.
// API: M:android.accounts.AccountManager#getAccounts()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_account_get_accounts(
    manager: *const c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const *mut c_void, usize),
    output: *mut c_void,
) -> *mut c_void {
    match (*manager.cast::<NativeContextAccountManager>()).account_objects() {
        Ok(accounts) => {
            let handles = accounts
                .iter()
                .map(|value| {
                    crate::native_account_framework_values::account_object::into_handle(value.clone())
                })
                .collect::<Vec<_>>();
            receive(output, handles.as_ptr(), handles.len());
            std::ptr::null_mut()
        }
        Err(original) => original.into_owned_handle(),
    }
}
fn validate(listener: &ListenerDispatch) -> Result<(), CallbackFailure> {
    if listener.struct_size as usize == size_of::<ListenerDispatch>()
        && listener.reserved == 0
        && listener.reserved2 == 0
    {
        Ok(())
    } else {
        Err(super::super::context_broadcasts::context_failure(
            "Account listener has a different actual API cohort".into(),
        ))
    }
}
/// Original add API. The Handler handle transfers even on listener validation failure.
/// # Safety
/// All borrowed spans/descriptors/source come from the same SDK cohort; source
/// independently roots the complete foreign consumer until its release returns.
// API: M:android.accounts.AccountManager#addOnAccountsUpdatedListener(android.accounts.OnAccountsUpdateListener,android.os.Handler,boolean,String[])
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_account_add_listener(
    manager: *const c_void,
    listener: *const ListenerDispatch,
    handler: *const c_void,
    immediate: bool,
    types: *const OptionalAccountType,
    count: usize,
    types_present: bool,
    source: *const Reference,
    code_source: *const Reference,
) -> *mut c_void {
    let handler = (!handler.is_null()).then(|| Handler::from_owned_native_handle(handler));
    let result = (|| {
        let listener = listener
            .as_ref()
            .map(|dispatch| {
                validate(dispatch)?;
                // Acquire code BEFORE invoking any APP target retain callback.
                // This separate resident root outlives Provider.release returning;
                // the Provider must not drop its last image from inside APP code.
                let code = code_source.as_ref().map(|source|
                    native_application_abi::SharedReference::from_owned(source.clone()));
                let source = source.as_ref().map(|source|
                    native_application_abi::SharedReference::from_owned(source.clone()));
                Ok::<Arc<dyn crate::native_account_client::AccountsUpdateListener>, CallbackFailure>(
                    Arc::new(Listener {
                        dispatch: dispatch.clone(),
                        _sources: ListenerSources { _target: source, _code: code },
                    }),
                )
            })
            .transpose()?;
        let types = if types_present {
            let values = std::slice::from_raw_parts(types, count)
                .iter()
                .map(|value| {
                    if value.data.is_null() {
                        Ok(None)
                    } else {
                        String::from_utf16(std::slice::from_raw_parts(value.data, value.len))
                            .map(Some)
                            .map_err(|_| {
                                super::super::context_broadcasts::context_failure(
                                    "Account listener invalid-UTF16 type wire is not paired".into(),
                                )
                            })
                    }
                })
                .collect::<Result<Vec<_>, _>>()?;
            Some(values)
        } else {
            None
        };
        (*manager.cast::<NativeContextAccountManager>()).add_on_accounts_updated_listener(
            listener,
            handler.as_ref(),
            immediate,
            types.as_deref(),
        )
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original remove API; no remote callback ID, Binder death unlink or new receiver is created.
/// # Safety
/// Manager/optional listener are the same live SDK objects borrowed through this call.
// API: M:android.accounts.AccountManager#removeOnAccountsUpdatedListener(android.accounts.OnAccountsUpdateListener)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_account_remove_listener(
    manager: *const c_void,
    listener: *const ListenerDispatch,
) -> *mut c_void {
    let result = (|| {
        let listener = listener
            .as_ref()
            .map(|dispatch| {
                validate(dispatch)?;
                Ok::<_, CallbackFailure>(Listener {
                    dispatch: dispatch.clone(),
                    _sources: ListenerSources { _target: None, _code: None },
                })
            })
            .transpose()?;
        (*manager.cast::<NativeContextAccountManager>()).remove_on_accounts_updated_listener(
            listener
                .as_ref()
                .map(|listener| listener as &dyn crate::native_account_client::AccountsUpdateListener),
        )
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
