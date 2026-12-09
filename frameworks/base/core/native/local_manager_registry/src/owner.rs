// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original services.jar LocalManagerRegistry, folded once in system_server.
//! Opaque existing facets and new typed Rust facets share ONE synchronized map.
use std::{any::Any, sync::{Arc, Mutex}};
#[cfg(not(native_services_image))]
use std::ffi::c_void;
/// Original duplicate-key IllegalStateException diagnostic.
#[derive(Debug, Eq, PartialEq)]
pub struct DuplicateManager(String);
impl std::fmt::Display for DuplicateManager {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} is already registered", self.0)
    }
}
impl std::error::Error for DuplicateManager {}
#[cfg(not(native_services_image))]
struct Opaque {
    context: *mut c_void, table: *const c_void, release: unsafe extern "C" fn(*mut c_void),
}
#[cfg(not(native_services_image))]
unsafe impl Send for Opaque {}
#[cfg(not(native_services_image))]
unsafe impl Sync for Opaque {}
#[cfg(not(native_services_image))]
impl Drop for Opaque { fn drop(&mut self) { unsafe { (self.release)(self.context); } } }
enum Value {
    #[cfg(not(native_services_image))]
    Opaque(Opaque),
    Typed(Arc<dyn Any + Send + Sync>),
}
struct Manager { name: String, value: Value }
struct Typed<T: ?Sized + Send + Sync + 'static>(Arc<T>);
// This is the original single map and its original process-lifetime roots.
// There is no removal, replacement, secondary map or manager authority here.
static MANAGERS: Mutex<Vec<Arc<Manager>>> = Mutex::new(Vec::new());
fn insert(manager: Arc<Manager>) -> Result<(), DuplicateManager> {
    let result = {
        let mut managers = MANAGERS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if managers.iter().any(|old| old.name == manager.name) {
            Err(DuplicateManager(manager.name.clone()))
        } else { managers.push(manager.clone()); Ok(()) }
    };
    // Rejection/final provider release is outside sManagers' original monitor.
    drop(manager); result
}
/// Existing same-product opaque facet registration; no C registry boundary remains.
/// # Safety
/// context/table/release are paired thread-safe operations of their original provider.
#[cfg(not(native_services_image))]
pub unsafe fn add_manager(name: &str, context: *mut c_void, table: *const c_void,
    release: unsafe extern "C" fn(*mut c_void)) -> Result<(), DuplicateManager> {
    insert(Arc::new(Manager { name: name.to_owned(), value: Value::Opaque(Opaque { context, table, release }) }))
}
/// Registers the actual same Rust manager under the original built-in class key.
/// The same map also enforces duplicates against the pre-existing opaque facets.
pub fn add_typed_manager<T: ?Sized + Send + Sync + 'static>(name: &str, manager: Arc<T>)
    -> Result<(), DuplicateManager> {
    insert(Arc::new(Manager { name: name.to_owned(), value: Value::Typed(Arc::new(Typed(manager))) }))
}
fn get(name: &str) -> Option<Arc<Manager>> {
    MANAGERS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter()
        .find(|manager| manager.name == name).cloned()
}
/// Actual typed getManager; absence is null, never a new readiness/cache policy.
/// The original built-in class key identifies one paired type. A type mismatch
/// indicates inconsistent registration.
pub fn get_typed_manager<T: ?Sized + Send + Sync + 'static>(name: &str) -> Option<Arc<T>> {
    let manager = get(name)?;
    match &manager.value {
        Value::Typed(value) => Some(value.downcast_ref::<Typed<T>>()
            .expect("paired original LocalManager interface type").0.clone()),
        #[cfg(not(native_services_image))]
        Value::Opaque(_) => panic!("typed LocalManager key has an unpaired opaque provider"),
    }
}
/// Existing acquired opaque LocalManager, retaining the exact same map entry.
#[cfg(not(native_services_image))]
pub struct LocalManager(Arc<Manager>);
#[cfg(not(native_services_image))]
impl LocalManager {
    /// Original nullable lookup for the existing opaque interface keys.
    pub fn get(name: &str) -> Option<Self> {
        let manager = get(name)?;
        assert!(matches!(&manager.value, Value::Opaque(_)), "paired original opaque LocalManager key");
        Some(Self(manager))
    }
    /// Same provider-owned opaque context, never another manager's state.
    pub fn context(&self) -> *mut c_void {
        match &self.0.value { Value::Opaque(value) => value.context, Value::Typed(_) => unreachable!() }
    }
    /// Same original provider table, borrowed until this lease is released.
    /// # Safety
    /// T must match the exact existing table registered under this class key.
    pub unsafe fn table<T>(&self) -> &T {
        match &self.0.value { Value::Opaque(value) => &*value.table.cast::<T>(), Value::Typed(_) => unreachable!() }
    }
}
