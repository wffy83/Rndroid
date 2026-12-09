// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AbstractContactsProvider's shared superclass state. CP2 and its internal
//! ProfileProvider keep distinct superclass/statistics objects, but the SAME
//! native transaction-holder key and serialization helper/listener.
use super::contacts_database::ContactsDatabaseHelper;
use native_application_abi::Reference;
use native_content_provider_client::ContentProvider;
use native_handler_runtime::CallbackFailure;
use native_provider_access_stats_client::ProviderAccessStats;
use std::ffi::c_void;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex};

// Each of the six actual provider fields uses a native pthread TLS key. The key
// has no Java weak-key/value map and does not store or discover other fields.
extern "C" {
    fn pthread_key_create(key: *mut u32, destructor: Option<unsafe extern "C" fn(*mut c_void)>) -> i32;
    fn pthread_key_delete(key: u32) -> i32;
    fn pthread_getspecific(key: u32) -> *mut c_void;
    fn pthread_setspecific(key: u32, value: *const c_void) -> i32;
}
struct FieldKey<T> { key: u32, kind: PhantomData<fn() -> T> }
impl<T> Drop for FieldKey<T> {
    fn drop(&mut self) {
        // Every nonempty slot retains this SAME key until its native thread exit.
        // Deleting a key earlier would discard its destructor and leak another thread's value.
        assert_eq!(unsafe { pthread_key_delete(self.key) }, 0);
    }
}
// Fields retire in declaration order: data first, then its actual provider data root,
// then the key. No pure image/code guard is needed: product code is resident.
struct ThreadValue<T> {
    value: Arc<T>,
    _owner: Reference,
    _key: Arc<FieldKey<T>>,
}
// ABI-INTEROP: pthread_key_create
unsafe extern "C" fn retire<T>(value: *mut c_void) {
    // pthread cleared the slot before invoking us. A final value Drop may safely
    // reenter this field; any newly installed value follows pthread's next TLS iteration.
    drop(Box::from_raw(value.cast::<ThreadValue<T>>()));
}
/// The actual provider field/key is shared by CP2 and ProfileProvider aliases.
/// Slots hold the SAME Arc<T>; only the originating OS thread can read its value.
pub(crate) struct ThreadField<T: Send + Sync + 'static> { key: Arc<FieldKey<T>> }
impl<T: Send + Sync + 'static> Clone for ThreadField<T> {
    fn clone(&self) -> Self { Self { key: self.key.clone() } }
}
impl<T: Send + Sync + 'static> ThreadField<T> {
    pub(crate) fn new() -> Result<Self, CallbackFailure> {
        let mut key = 0;
        let code = unsafe { pthread_key_create(&mut key, Some(retire::<T>)) };
        if code != 0 { return Err(CallbackFailure::new(std::io::Error::from_raw_os_error(code))); }
        Ok(Self { key: Arc::new(FieldKey { key, kind: PhantomData }) })
    }
    pub(crate) fn get(&self) -> Result<Option<Arc<T>>, CallbackFailure> {
        let value = unsafe { pthread_getspecific(self.key.key) }.cast::<ThreadValue<T>>();
        // Arc cloning retains the actual data without invoking T or a foreign callback.
        Ok(unsafe { value.as_ref() }.map(|value| value.value.clone()))
    }
    pub(crate) fn set(&self, value: Option<Arc<T>>, owner: &Reference)
        -> Result<(), CallbackFailure> {
        let replacement = value.map(|value| Box::new(ThreadValue {
            value, _owner: owner.clone(), _key: self.key.clone(),
        }));
        let replacement = replacement.map_or(std::ptr::null_mut(), Box::into_raw);
        let previous = unsafe { pthread_getspecific(self.key.key) }.cast::<ThreadValue<T>>();
        let code = unsafe { pthread_setspecific(self.key.key, replacement.cast()) };
        if code != 0 {
            if !replacement.is_null() { unsafe { drop(Box::from_raw(replacement)); } }
            return Err(CallbackFailure::new(std::io::Error::from_raw_os_error(code)));
        }
        // Native publication completes before old T/provider releases can reenter this field.
        if !previous.is_null() { unsafe { drop(Box::from_raw(previous)); } }
        Ok(())
    }
}

// No ContactsTransaction is manufactured by startup. Its first allocation is
// the original mutation path; the startup holder is a real key with null value.
#[allow(dead_code)] // Original mutation state; that consumer is not paired by startup.
pub(crate) struct ContactsTransaction {
    pub(crate) batch: bool,
    pub(crate) databases: Vec<native_sqlite_runtime_client::Database>,
    pub(crate) database_tags: Vec<(Vec<u16>, native_sqlite_runtime_client::Database)>,
    pub(crate) dirty: bool,
    pub(crate) yield_failed: bool,
}

#[allow(dead_code)] // Preserve original serializeOn captures for the mutation path.
pub(crate) struct Serialization {
    pub(crate) helper: Arc<ContactsDatabaseHelper>,
    pub(crate) tag: Vec<u16>,
    pub(crate) listener: std::sync::Weak<super::contacts_provider::ContactsProvider2>,
}
#[derive(Default)]
struct Fields {
    helper: Option<Arc<ContactsDatabaseHelper>>,
    transaction_holder: Option<ThreadField<ContactsTransaction>>,
    serialize_on: Option<Serialization>,
}
pub(crate) struct AbstractContactsProvider {
    pub(crate) base: ContentProvider,
    #[allow(dead_code)] // Original field initializer; mutation accounting is outside startup.
    pub(crate) stats: ProviderAccessStats,
    fields: Mutex<Fields>,
}
impl AbstractContactsProvider {
    pub(crate) fn new() -> Result<Self, CallbackFailure> {
        // Super constructor and then the original Abstract field initializer.
        Ok(Self {
            base: ContentProvider::new()?,
            stats: ProviderAccessStats::new()?,
            fields: Mutex::new(Fields::default()),
        })
    }
    pub(crate) fn on_create(
        &self,
        helper: Arc<ContactsDatabaseHelper>,
        transaction_holder: ThreadField<ContactsTransaction>,
    ) {
        self.fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .helper = Some(helper);
        self.fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .transaction_holder = Some(transaction_holder);
    }
    pub(crate) fn helper(&self) -> Result<Arc<ContactsDatabaseHelper>, CallbackFailure> {
        self.fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .helper
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn serialize_on(
        &self,
        helper: Arc<ContactsDatabaseHelper>,
        tag: &[u16],
        listener: std::sync::Weak<super::contacts_provider::ContactsProvider2>,
    ) {
        // Three immediate field writes, in the original setter order. No foreign
        // call or callback executes under the short storage loans.
        self.fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .serialize_on = Some(Serialization {
            helper,
            tag: tag.to_vec(),
            listener,
        });
    }
}
