// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless AccountManager API/listener projection. The two maps and Handler work
//! stay exclusively in the original Framework AccountManager allocation.
use super::Account;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::{CallbackFailure, Handler};
use std::{ffi::c_void, mem::size_of, ptr::NonNull, sync::Arc};

/// One nullable String input, synchronously borrowed by the original API owner.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OptionalAccountType {
    /// Null means the original null String, independently of an empty String.
    pub data: *const u16,
    /// Number of UTF-16 units in a nonnull String.
    pub len: usize,
}

/// Thin callback description of the actual listener object, not a Binder endpoint.
#[repr(C)]
#[derive(Clone)]
pub struct ListenerDispatch {
    /// Exact ABI cohort size.
    pub struct_size: u32,
    /// Reserved, zero.
    pub reserved: u32,
    /// Same allocating listener target; retained/released by its original APP.
    pub object: SharedReference,
    /// Stable per-object Object identity hash, a language-level field rather than a service ID.
    pub identity_hash_code: i32,
    /// Reserved, zero.
    pub reserved2: u32,
    /// Transfers one retention of each original Account object to a fresh Account[].
    /// Failure transfers the original CallbackFailure once.
    pub updated: unsafe extern "C" fn(*const c_void, *const *mut c_void, usize) -> *mut c_void,
}

/// Original OnAccountsUpdateListener callback. Each invocation owns a distinct
/// mutable array, while its Account elements retain the original immutable identities.
pub trait OnAccountsUpdateListener: Send + Sync + 'static {
    /// Original callback on the supplied Handler (or constructor's main Handler).
    fn on_accounts_updated(&self, accounts: Vec<Account>) -> Result<(), CallbackFailure>;
}
struct Listener<T> {
    target: Arc<T>,
}
/// Original callback object identity. Clone retains the same object, not a new registration.
#[derive(Clone)]
pub struct AccountsUpdateListener(ListenerDispatch);
impl AccountsUpdateListener {
    /// Creates only this APP's callback allocation, without registering anything.
    /// The actual component/code root is supplied at the real add API publication.
    pub fn new<T: OnAccountsUpdateListener>(target: Arc<T>) -> Self {
        // API: M:android.accounts.AccountManager#addOnAccountsUpdatedListener(android.accounts.OnAccountsUpdateListener,android.os.Handler,boolean,String[])
        unsafe extern "C" fn retain<T>(data: *const c_void) {
            Arc::increment_strong_count(data.cast::<Listener<T>>());
        }
        // API: M:android.accounts.AccountManager#removeOnAccountsUpdatedListener(android.accounts.OnAccountsUpdateListener)
        unsafe extern "C" fn release<T>(data: *const c_void) {
            drop(Arc::from_raw(data.cast::<Listener<T>>()));
        }
        // API: M:android.accounts.OnAccountsUpdateListener#onAccountsUpdated(android.accounts.Account[])
        unsafe extern "C" fn updated<T: OnAccountsUpdateListener>(
            data: *const c_void,
            handles: *const *mut c_void,
            length: usize,
        ) -> *mut c_void {
            let handles = std::slice::from_raw_parts(handles, length);
            let accounts = handles
                .iter()
                .map(|value| {
                    Account::from_owned_handle(
                        NonNull::new(*value).expect("original nonnull Account element"),
                    )
                })
                .collect();
            (*data.cast::<Listener<T>>())
                .target
                .on_accounts_updated(accounts)
                .err()
                .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        extern "C" {
            fn arc4random() -> u32;
        }
        let object = Arc::new(Listener { target });
        Self(ListenerDispatch {
            struct_size: size_of::<ListenerDispatch>() as u32,
            reserved: 0,
            object: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
                Arc::into_raw(object).cast(),
                retain::<T>,
                release::<T>,
            )) },
            identity_hash_code: (unsafe { arc4random() } & 0x7fff_ffff) as i32,
            reserved2: 0,
            updated: updated::<T>,
        })
    }
}

/// Same Context-selected Framework manager. No cache/listener state lives in this SDK.
#[derive(Clone)]
pub struct AccountManager(Reference);
impl AccountManager {
    /// Adopts one manager facade published by its actual Framework Context getter.
    /// # Safety
    /// Reference was issued by native_context_sdk_account_manager in this API cohort.
    pub unsafe fn from_reference(reference: Reference) -> Self {
        Self(reference)
    }

    /// Original getAccounts(), preserving Account object identities in the owner cache.
    pub fn get_accounts(&self) -> Result<Vec<Account>, CallbackFailure> {
        // API: M:android.accounts.AccountManager#getAccounts()
        unsafe extern "C" fn receive(output: *mut c_void, handles: *const *mut c_void, len: usize) {
            let handles = std::slice::from_raw_parts(handles, len);
            *output.cast::<Vec<Account>>() = handles
                .iter()
                .map(|handle| {
                    Account::from_owned_handle(
                        NonNull::new(*handle).expect("original Account element"),
                    )
                })
                .collect();
        }
        let mut output = Vec::new();
        let failure = unsafe {
            native_context_sdk_account_get_accounts(
                self.0.as_ptr(),
                receive,
                (&mut output as *mut Vec<Account>).cast(),
            )
        };
        outcome(failure).map(|()| output)
    }

    /// Original addOnAccountsUpdatedListener. The whole actual consumer/code root is
    /// retained before any table/receiver/Binder operation can accept the listener.
    /// `source` is its actual component; `code_source` is an independently rooted
    /// resident Application, released by Framework only after APP target release returns.
    pub fn add_on_accounts_updated_listener(
        &self,
        listener: Option<&AccountsUpdateListener>,
        handler: Option<&Handler>,
        update_immediately: bool,
        account_types: Option<&[Option<&[u16]>]>,
        source: &Reference,
        code_source: &Reference,
    ) -> Result<(), CallbackFailure> {
        let values = account_types.map(|types| {
            types
                .iter()
                .map(|value| OptionalAccountType {
                    data: value.map_or(std::ptr::null(), |text| text.as_ptr()),
                    len: value.map_or(0, <[u16]>::len),
                })
                .collect::<Vec<_>>()
        });
        // Both roots remain borrowed from the original callback issuer through
        // the synchronous API; the resident Framework retains them in drop order.
        let handler = handler.map_or(std::ptr::null(), |handler| {
            handler.clone().into_owned_native_handle()
        });
        let failure = unsafe {
            native_context_sdk_account_add_listener(
                self.0.as_ptr(),
                listener.map_or(std::ptr::null(), |listener| &listener.0),
                handler,
                update_immediately,
                values
                    .as_ref()
                    .map_or(std::ptr::null(), |values| values.as_ptr()),
                values.as_ref().map_or(0, Vec::len),
                values.is_some(),
                source,
                code_source,
            )
        };
        outcome(failure)
    }

    /// Original remove with the same listener identity, including legal null validation.
    pub fn remove_on_accounts_updated_listener(
        &self,
        listener: Option<&AccountsUpdateListener>,
    ) -> Result<(), CallbackFailure> {
        outcome(unsafe {
            native_context_sdk_account_remove_listener(
                self.0.as_ptr(),
                listener.map_or(std::ptr::null(), |listener| &listener.0),
            )
        })
    }
}
fn outcome(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}
extern "C" {
    fn native_context_sdk_account_get_accounts(
        manager: *const c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const *mut c_void, usize),
        output: *mut c_void,
    ) -> *mut c_void;
    fn native_context_sdk_account_add_listener(
        manager: *const c_void,
        listener: *const ListenerDispatch,
        handler: *const c_void,
        immediate: bool,
        types: *const OptionalAccountType,
        count: usize,
        types_present: bool,
        source: *const Reference,
        code_source: *const Reference,
    ) -> *mut c_void;
    fn native_context_sdk_account_remove_listener(
        manager: *const c_void,
        listener: *const ListenerDispatch,
    ) -> *mut c_void;
}
