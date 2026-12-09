// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Safe overrides of the original ViewGroup nested-scroll parent callbacks.
#![deny(unsafe_op_in_unsafe_fn)]

use super::nested_scroll_callback_abi::{Action, ParentCallback, SuperCall};
use super::{object_abi::Object, ScopedViewResult, View, ViewCallback, ViewOverrides};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr};

type Result<T> = std::result::Result<T, CallbackFailure>;
type Base<'a, T> = &'a dyn Fn() -> Result<T>;
type BasePreScroll<'a> = &'a dyn Fn(&mut [i32; 2]) -> Result<()>;
type Start<T, R> = fn(ViewCallback<'_, T>, &ScopedViewResult<'_>, &ScopedViewResult<'_>, i32, Base<'_, R>) -> Result<R>;
type Stop<T> = fn(ViewCallback<'_, T>, &ScopedViewResult<'_>, Base<'_, ()>) -> Result<()>;
type Scroll<T> = fn(ViewCallback<'_, T>, &ScopedViewResult<'_>, [i32; 2], [i32; 2], Base<'_, ()>) -> Result<()>;
type PreScroll<T> = fn(ViewCallback<'_, T>, &ScopedViewResult<'_>, [i32; 2], &mut [i32; 2], BasePreScroll<'_>) -> Result<()>;
type Fling<T> = fn(ViewCallback<'_, T>, &ScopedViewResult<'_>, [f32; 2], bool, Base<'_, bool>) -> Result<bool>;
type PreFling<T> = fn(ViewCallback<'_, T>, &ScopedViewResult<'_>, [f32; 2], Base<'_, bool>) -> Result<bool>;

/// Nested callbacks receive the actual descendant and a synchronous call to the
/// corresponding native superclass method. Pre-scroll passes the real mutable
/// consumed pair to the override, which may also pass it to the superclass.
pub struct NestedScrollCallbacks<T> {
    /// Decides whether to accept this descendant on the given axes.
    pub on_start_nested_scroll: Option<Start<T, bool>>,
    /// Runs after the child has published this parent as the accepted parent.
    pub on_nested_scroll_accepted: Option<Start<T, ()>>,
    /// Ends the accepted session for this target.
    pub on_stop_nested_scroll: Option<Stop<T>>,
    /// Receives consumed and remaining distances.
    pub on_nested_scroll: Option<Scroll<T>>,
    /// May consume part or all of the requested distance.
    pub on_nested_pre_scroll: Option<PreScroll<T>>,
    /// Receives the original velocity and whether the target consumed it.
    pub on_nested_fling: Option<Fling<T>>,
    /// Can take the fling before the target starts it.
    pub on_nested_pre_fling: Option<PreFling<T>>,
}

impl<T> NestedScrollCallbacks<T> {
    /// All parent callbacks inherit their concrete native superclass.
    pub const INHERITED: Self = Self {
        on_start_nested_scroll: None,
        on_nested_scroll_accepted: None,
        on_stop_nested_scroll: None,
        on_nested_scroll: None,
        on_nested_pre_scroll: None,
        on_nested_fling: None,
        on_nested_pre_fling: None,
    };

    fn has_overrides(&self) -> bool {
        self.on_start_nested_scroll.is_some() || self.on_nested_scroll_accepted.is_some()
            || self.on_stop_nested_scroll.is_some() || self.on_nested_scroll.is_some()
            || self.on_nested_pre_scroll.is_some() || self.on_nested_fling.is_some()
            || self.on_nested_pre_fling.is_some()
    }
}

pub(super) fn callback<T: 'static, S: ViewOverrides<T>>() -> Option<ParentCallback> {
    S::NESTED_SCROLL.has_overrides().then_some(invoke::<T, S>)
}

// API: M:android.view.ViewGroup#onStartNestedScroll(android.view.View,android.view.View,int)
unsafe extern "C" fn invoke<T: 'static, S: ViewOverrides<T>>(
    data: *const c_void, view: &View<'_>, target: &Object, action: &Action<&Object>,
    consumed: *mut [i32; 2], base: &SuperCall, output: *mut bool,
) -> *mut c_void {
    let callbacks = S::NESTED_SCROLL;
    let receiver = unsafe { ViewCallback::issue(data, view) };
    let target = ScopedViewResult::borrowed(target);
    let call = |consumed| {
        let mut handled = false;
        let failure = unsafe { (base.invoke)(base.data, consumed, &mut handled) };
        if failure.is_null() { Ok(handled) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    };
    let base_flag = || call(ptr::null_mut());
    let base_void = || base_flag().map(|_| ());
    let result = match *action {
        Action::Start { child, axes } => match callbacks.on_start_nested_scroll {
            Some(invoke) => invoke(receiver, &ScopedViewResult::borrowed(child), &target, axes, &base_flag),
            None => base_flag(),
        },
        Action::Accepted { child, axes } => match callbacks.on_nested_scroll_accepted {
            Some(invoke) => invoke(receiver, &ScopedViewResult::borrowed(child), &target, axes, &base_void),
            None => base_void(),
        }.map(|_| false),
        Action::Stop => match callbacks.on_stop_nested_scroll {
            Some(invoke) => invoke(receiver, &target, &base_void),
            None => base_void(),
        }.map(|_| false),
        Action::Scroll { consumed, unconsumed } => match callbacks.on_nested_scroll {
            Some(invoke) => invoke(receiver, &target, consumed, unconsumed, &base_void),
            None => base_void(),
        }.map(|_| false),
        Action::PreScroll { delta } => {
            let consumed = unsafe { &mut *consumed };
            let base_pre_scroll = |consumed: &mut [i32; 2]| call(ptr::from_mut(consumed)).map(|_| ());
            match callbacks.on_nested_pre_scroll {
                Some(invoke) => invoke(receiver, &target, delta, consumed, &base_pre_scroll),
                None => base_pre_scroll(consumed),
            }.map(|_| false)
        }
        Action::Fling { velocity, consumed } => match callbacks.on_nested_fling {
            Some(invoke) => invoke(receiver, &target, velocity, consumed, &base_flag),
            None => base_flag(),
        },
        Action::PreFling { velocity } => match callbacks.on_nested_pre_fling {
            Some(invoke) => invoke(receiver, &target, velocity, &base_flag),
            None => base_flag(),
        },
    };
    match result {
        Ok(value) => { unsafe { output.write(value) }; ptr::null_mut() }
        Err(failure) => failure.into_owned_handle(),
    }
}
