// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use native_application_abi::Reference;
use native_context_abi::StatusRef;
use std::ffi::c_void;
// Missing is 0 on other results, 1 for trust, 2 for notification. Only the original
// ServiceNotFoundException is caught by Context's CachedServiceFetcher.
pub type Complete = unsafe extern "C" fn(*mut c_void, StatusRef, *mut c_void, u8, *const Reference);
