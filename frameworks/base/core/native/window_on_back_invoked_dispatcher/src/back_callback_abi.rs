// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The actual finite IOnBackInvokedCallback overrides, not generated dispatch.
#[repr(C)]
#[derive(Clone)]
/// Same original back-callback Stub and its finite overridden method dispatch.
pub struct Override{
    /// Same declaring object/code and original enclosing-source metadata.
    pub declaration:native_binder_constructor_abi::Declaration,
    /// Dispatches the selected original callback method on that rooted receiver.
    pub invoke:unsafe extern "C" fn(*const native_application_abi::Reference,u32)->*mut std::ffi::c_void,
}
