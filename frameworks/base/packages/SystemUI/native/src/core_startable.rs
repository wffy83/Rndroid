// Copyright (C) 2010 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The original SystemUI CoreStartable contract and same-object Dumpable facet.
use crate::dump_manager::Dumpable;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Actual allocating class facts. These do not come from a factory request/key.
pub struct StartableClass {
    pub name: &'static str,
    pub simple_name: &'static str,
}
pub trait CoreStartable: Dumpable {
    fn class_identity(&self) -> StartableClass;
    fn start(&self) -> Result<(), CallbackFailure>;
    // Original interface body is empty, unlike a missing start() implementation.
    fn on_boot_completed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original interface's empty default, overridden by each actual startable as needed.
    fn on_configuration_changed(&self, _configuration: &native_configuration_client::Configuration)
        -> Result<(), CallbackFailure> { Ok(()) }
}

/// Two interface views of one actual allocation, without a proxy Dumpable or
/// a copied registration state. Rust 1.68 cannot upcast an Arc<dyn CoreStartable>.
#[derive(Clone)]
pub struct Startable {
    pub object: Arc<dyn CoreStartable>,
    pub dumpable: Arc<dyn Dumpable>,
}
impl Startable {
    pub fn from_object<T: CoreStartable + 'static>(object: Arc<T>) -> Self {
        Self { object: object.clone(), dumpable: object }
    }
}

pub type Provider = Arc<dyn Fn() -> Result<Startable, CallbackFailure> + Send + Sync>;

/// Dagger's compiled-in class name and its original lazy provider.
pub type NamedProvider = (&'static str, Provider);

/// Preserves SystemUIApplication's class-name order and per-user replacement.
pub(crate) fn put_provider(providers: &mut Vec<NamedProvider>, name: &'static str, provider: Provider) {
    match providers.binary_search_by(|(key, _)| key.encode_utf16().cmp(name.encode_utf16())) {
        Ok(index) => drop(std::mem::replace(&mut providers[index].1, provider)),
        Err(index) => providers.insert(index, (name, provider)),
    }
}

/// Original VendorServices body, which really is empty in the AOSP baseline.
pub struct VendorServices;
impl Dumpable for VendorServices {}
impl CoreStartable for VendorServices {
    fn class_identity(&self) -> StartableClass {
        StartableClass { name: "com.android.systemui.VendorServices", simple_name: "VendorServices" }
    }
    fn start(&self) -> Result<(), CallbackFailure> { Ok(()) }
}
