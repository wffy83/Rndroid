// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Random() API projection. Shared seedUniquifier/nanoTime/48-bit
//! instance algorithms stay in the already mature sole Core Random owner.
/// # Safety
/// One owned original Random instance transfers exactly once to its caller.
#[cfg(target_os = "android")]
// API: C:java.util.Random#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_java_random_create_default() -> crate::native_java_random_abi::RandomReference {
    super::sdk_reference(super::JavaRandom::new_default())
}
