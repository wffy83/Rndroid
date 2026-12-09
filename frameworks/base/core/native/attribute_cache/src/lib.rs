// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/policy/AttributeCache.java
// Copyright (C) 2007 The Android Open Source Project

//! The process-local `com.android.internal.policy.AttributeCache` owner.

use crate::native_activity_thread_runtime::ActivityThreadStartupError;
use crate::native_context_impl::NativeApplicationContext;
use crate::native_configuration::Configuration;
use native_system_resources_client::ThemedTypedArray;
use parking_lot::ReentrantMutex;
use std::cell::RefCell;
use std::sync::{Arc, Mutex};

const CONFIG_FONT_SCALE: u32 = 0x4000_0000;
const CONFIG_KEYBOARD_HIDDEN: u32 = 0x20;
const CONFIG_ORIENTATION: u32 = 0x80;
const CACHE_SIZE: usize = 4;

struct Entry {
    // Original Entry.context: the very Context used to obtain this array,
    // retained even if reentrant package eviction replaces its LRU entry.
    context: NativeApplicationContext,
    resource_id: u32,
    // Java's ArrayMap<int[], Entry> compares the actual styleable-array identity.
    styleable_identity: usize,
    array: Arc<Mutex<ThemedTypedArray>>,
}

// SAFETY: Entry is private and its sole constructor is the get() cache-miss branch below.
// That branch calls the concrete ContextImpl.obtain_styled_attributes_style, which delegates
// only to Theme.obtain_styled_attributes_null: the original mXml is always None. Inspectors
// receive only &ThemedTypedArray, so they cannot replace that member; recycle only clears it.
// Every other retained field was already Send, and each access/recycle remains serialized by
// this same Entry array mutex after the original cache monitor is released. This permission
// belongs to the original null-AttributeSet cache Entry, not to ThemedTypedArray or Parser:
// an XML-derived array/cursor remains !Send/!Sync and cannot be inserted through this owner.
unsafe impl Send for Entry {}

struct Package {
    name: String,
    context: NativeApplicationContext,
    entries: Vec<Entry>,
}

impl Package {
    fn recycle(mut self) -> Result<(), ActivityThreadStartupError> {
        for entry in &mut self.entries {
            entry.array.lock().map_err(|_| "AttributeCache TypedArray lock poisoned".to_owned())?
                .recycle()?;
        }
        self.context.context_resources().map_err(|error| error.to_string())?
            .ok_or_else(native_context_sdk::null_pointer_failure)?
            .flush_layout_cache().map_err(Into::into)
    }
}

struct AttributeCache {
    context: NativeApplicationContext,
    configuration: Configuration,
    // Oldest first, newest last; the original LruCache has exactly four packages.
    packages: Vec<Package>,
}

static INSTANCE: ReentrantMutex<RefCell<Option<AttributeCache>>> =
    ReentrantMutex::new(RefCell::new(None));

/// Original AttributeCache.init keeps the supplied Context, whether from system_server
/// or its real APP consumer. Its existing inward resource route reaches that same AT.
pub fn init(context: NativeApplicationContext) {
    let guard = INSTANCE.lock();
    let mut instance = guard.borrow_mut();
    if instance.is_some() { return; }
    *instance = Some(AttributeCache {
        context, configuration: Configuration::default(),
        packages: Vec::with_capacity(CACHE_SIZE),
    });
}

/// Original synchronized `get(package,resId,styleable,user)` with its package-LRU and
/// styleable-array identity. The cache monitor is released before caller inspection, as after
/// Java get returns its Entry. The Entry's own lock serializes an overlapping remove/recycle.
pub fn get<T>(package_name: &str, resource_id: u32, styleable: &'static [u32], user_id: i32,
    inspect: impl FnOnce(&ThemedTypedArray) -> Result<T, native_handler_runtime::CallbackFailure>) -> Result<Option<T>, native_handler_runtime::CallbackFailure> {
    get_with_context(package_name, resource_id, styleable, user_id, |_, array| inspect(array))
}

/// The same original Entry's Context and array. This is a second projection of
/// get's return fields, not another lookup/cache or a reconstructed Context.
pub fn get_with_context<T>(package_name: &str, resource_id: u32, styleable: &'static [u32], user_id: i32,
    inspect: impl FnOnce(&NativeApplicationContext, &ThemedTypedArray)
        -> Result<T, native_handler_runtime::CallbackFailure>) -> Result<Option<T>, native_handler_runtime::CallbackFailure> {
    (|| -> Result<_, crate::native_activity_thread_runtime::ActivityThreadStartupError> {
    let (context, array) = {
        let guard = INSTANCE.lock();
        let (system_context, package_context) = {
            let mut state = guard.borrow_mut();
            let cache = state.as_mut().ok_or("AttributeCache.init has not run")?;
            let package_context = cache.packages.iter().position(|package|
                package.name == package_name).map(|index| {
                let package = cache.packages.remove(index);
                let context = package.context.clone();
                cache.packages.push(package);
                context
            });
            (cache.context.clone(), package_context)
        };
        let package_context = if let Some(context) = package_context { context } else {
            const WINDOW_MANAGER_TRACE: u64 = 1 << 5;
            let tracing = crate::native_trace_client::is_tag_enabled(WINDOW_MANAGER_TRACE);
            if tracing {
                let name = format!("AttributeCache.createPackageContext:{package_name}");
                crate::native_trace_client::trace_begin(WINDOW_MANAGER_TRACE, Some(&name));
            }
            let context = system_context.create_package_context_resource_only(package_name, user_id);
            if tracing {
                crate::native_trace_client::trace_end(WINDOW_MANAGER_TRACE);
            }
            let Some(context) = context? else { return Ok(None); };
            let mut state = guard.borrow_mut();
            let cache = state.as_mut().ok_or("AttributeCache.init disappeared")?;
            if let Some(index) = cache.packages.iter().position(|package|
                package.name == package_name) {
                // A same-thread reentrant cache call may have populated this name while the
                // outer monitor stayed held across createPackageContextAsUser.
                cache.packages.remove(index);
            }
            if cache.packages.len() == CACHE_SIZE {
                // LruCache.entryRemoved has no override: size eviction does not recycle entries.
                cache.packages.remove(0);
            }
            cache.packages.push(Package { name: package_name.to_owned(),
                context: context.clone(), entries: Vec::new() });
            context
        };
        let identity = styleable.as_ptr() as usize;
        let existing = {
            let state = guard.borrow();
            state.as_ref().and_then(|cache| cache.packages.last())
                .and_then(|package| package.entries.iter().find(|entry|
                    entry.resource_id == resource_id && entry.styleable_identity == identity))
                .map(|entry| (entry.context.clone(), Arc::clone(&entry.array)))
        };
        if let Some(entry) = existing { entry } else {
            // Original Entry constructor catch is only Resources.NotFound;
            // unknown/Error failures do not become a missing cache entry.
            let value = match package_context.obtain_styled_attributes_style(resource_id, styleable) {
                Err(failure) if matches!(native_throwable_sdk::catch_membership(&failure),
                    Some(native_throwable_sdk::CatchMembership::ResourcesNotFound)) => return Ok(None),
                result => result?,
            };
            let array = Arc::new(Mutex::new(value));
            let mut state = guard.borrow_mut();
            let cache = state.as_mut().ok_or("AttributeCache.init disappeared")?;
            if let Some(package) = cache.packages.iter_mut().find(|package|
                package.name == package_name) {
                package.entries.push(Entry { context: package_context.clone(), resource_id,
                    styleable_identity: identity, array: Arc::clone(&array) });
            }
            (package_context, array)
        }
    };
    let array = array.lock().map_err(|_| "AttributeCache TypedArray lock poisoned".to_owned())?;
    inspect(&context, &array).map(Some).map_err(Into::into)
    })().map_err(crate::native_activity_thread_runtime::ActivityThreadStartupError::into_callback_failure)
}

/// Original removePackage evicts the package and recycles every retained TypedArray.
pub fn remove_package(package_name: &str) -> Result<(), native_handler_runtime::CallbackFailure> {
    (|| -> Result<_, ActivityThreadStartupError> {
    let guard = INSTANCE.lock();
    let removed = {
        let mut instance = guard.borrow_mut();
        instance.as_mut().and_then(|cache| cache.packages.iter().position(|package|
            package.name == package_name).map(|index| cache.packages.remove(index)))
    };
    if let Some(package) = removed { package.recycle()?; }
    Ok(())
    })().map_err(ActivityThreadStartupError::into_callback_failure)
}

/// Original updateConfiguration only evicts on changes outside its three high-frequency flags.
pub fn update_configuration(config: &Configuration) -> Result<(), String> {
    let guard = INSTANCE.lock();
    let mut instance = guard.borrow_mut();
    let Some(cache) = instance.as_mut() else { return Ok(()); };
    let changes = cache.configuration.update_from(config, true)?;
    if changes & !(CONFIG_FONT_SCALE | CONFIG_KEYBOARD_HIDDEN | CONFIG_ORIENTATION) != 0 {
        // LruCache.evictAll has the same default entryRemoved no-op as size eviction.
        cache.packages.clear();
    }
    Ok(())
}

/// Original singleton init for the actual same Context, not a synthetic System Context.
/// # Safety
/// context is a live Context SDK issuer loan; no APP Rust layout is decoded.
// API: M:com.android.internal.policy.AttributeCache#init(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_attribute_cache_sdk_init(context:*const std::ffi::c_void)->*mut std::ffi::c_void{
    match context.cast::<NativeApplicationContext>().as_ref(){
        Some(context)=>{init(context.clone());std::ptr::null_mut()},
        None=>native_throwable_sdk::null_pointer_failure().into_owned_handle(),
    }
}
