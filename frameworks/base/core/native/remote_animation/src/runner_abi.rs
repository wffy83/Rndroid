// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Finite overrides of the original IRemoteAnimationRunner.Stub constructor.
use native_application_abi::Reference;
#[repr(C)]
#[derive(Clone)]
/// Same original runner Stub's finite override declaration and lifetime.
pub struct Override{
    /// Constructor-issued same object, independent code and weak-outer source metadata.
    pub declaration:native_binder_constructor_abi::Declaration,
    /// Original onAnimationCancelled override, called with that same rooted receiver.
    // API: M:android.view.IRemoteAnimationRunner#onAnimationCancelled()
    pub cancelled:unsafe extern "C" fn(*const Reference)->*mut std::ffi::c_void,
}
