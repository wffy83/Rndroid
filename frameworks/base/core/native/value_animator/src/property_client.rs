// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pairs property operations with the exact strong target returned by acquisition.
use super::{object_abi::Property, value_client::{callback_result, local_reference, arc_reference}};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::ManuallyDrop, rc::Rc, sync::Arc};

type Result<T> = std::result::Result<T, CallbackFailure>;

struct Callbacks<A, L, T> {
    acquire: A,
    get: fn(&L) -> Result<T>,
    set: fn(&L, T) -> Result<()>,
}

trait RetainedTarget: 'static {
    fn into_reference(self) -> Reference;

    /// The returned smart pointer borrows the strong count held by the caller.
    unsafe fn borrow_raw(data: *const c_void) -> ManuallyDrop<Self>
    where
        Self: Sized;
}

impl<C: 'static> RetainedTarget for Rc<C> {
    fn into_reference(self) -> Reference { local_reference(self) }

    unsafe fn borrow_raw(data: *const c_void) -> ManuallyDrop<Self> {
        ManuallyDrop::new(unsafe { Rc::from_raw(data.cast::<C>()) })
    }
}

impl<C: 'static> RetainedTarget for Arc<C> {
    fn into_reference(self) -> Reference { arc_reference(self) }

    unsafe fn borrow_raw(data: *const c_void) -> ManuallyDrop<Self> {
        ManuallyDrop::new(unsafe { Arc::from_raw(data.cast::<C>()) })
    }
}

impl<'name, T: 'static> Property<'name, T> {
    /// Acquires the original target on the animator's Looper for each use.
    /// The acquisition closure normally retains a weak target and returns
    /// None when that target is gone.
    pub fn from_rc_target<C: 'static>(
        name: Option<&'name [u16]>,
        identity: usize,
        acquire: impl Fn() -> Result<Option<Rc<C>>> + 'static,
        get: fn(&Rc<C>) -> Result<T>,
        set: fn(&Rc<C>, T) -> Result<()>,
    ) -> Self {
        Self::with_callbacks(name, identity, Callbacks { acquire, get, set })
    }

    /// Uses the existing Arc without authorizing access on a foreign thread.
    /// Acquisition, property operations and retirement use the animator's Looper.
    pub fn from_arc_target<C: 'static>(
        name: Option<&'name [u16]>,
        identity: usize,
        acquire: impl Fn() -> Result<Option<Arc<C>>> + 'static,
        get: fn(&Arc<C>) -> Result<T>,
        set: fn(&Arc<C>, T) -> Result<()>,
    ) -> Self {
        Self::with_callbacks(name, identity, Callbacks { acquire, get, set })
    }

    fn with_callbacks<A, L>(
        name: Option<&'name [u16]>,
        identity: usize,
        callbacks: Callbacks<A, L, T>,
    ) -> Self
    where
        A: Fn() -> Result<Option<L>> + 'static,
        L: RetainedTarget,
    {
        let callbacks = local_reference(Rc::new(callbacks));
        unsafe {
            Self::from_owner_parts(name, identity, callbacks, acquire::<A, L, T>, get::<A, L, T>, set::<A, L, T>)
        }
    }
}

// API: M:android.util.Property#get(T)
unsafe extern "C" fn acquire<A, L, T>(data: *const c_void, present: *mut bool, out: *mut Reference) -> *mut c_void
where
    A: Fn() -> Result<Option<L>>,
    L: RetainedTarget,
{
    let callbacks = unsafe { &*data.cast::<Callbacks<A, L, T>>() };
    callback_result(|| {
        let target = (callbacks.acquire)()?;
        unsafe { present.write(target.is_some()) };
        if let Some(target) = target {
            unsafe { out.write(target.into_reference()) };
        }
        Ok(())
    })
}

// API: M:android.util.Property#get(T)
unsafe extern "C" fn get<A, L: RetainedTarget, T>(
    data: *const c_void, target: *const c_void, out: *mut T,
) -> *mut c_void {
    let callbacks = unsafe { &*data.cast::<Callbacks<A, L, T>>() };
    let target = unsafe { L::borrow_raw(target) };
    callback_result(|| {
        let value = (callbacks.get)(&target)?;
        unsafe { out.write(value) };
        Ok(())
    })
}

// API: M:android.util.Property#set(T,V)
unsafe extern "C" fn set<A, L: RetainedTarget, T>(
    data: *const c_void, target: *const c_void, value: T,
) -> *mut c_void {
    let callbacks = unsafe { &*data.cast::<Callbacks<A, L, T>>() };
    let target = unsafe { L::borrow_raw(target) };
    callback_result(|| (callbacks.set)(&target, value))
}
