// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure default-constructor SDK; no seed/clock/entropy state is copied.
impl super::JavaRandom {
    /// Constructs the original default-seeded Random in the shared Core owner.
    /// No APP-side seed, clock read or entropy state is introduced.
    #[cfg(target_os = "android")]
    pub fn new_default() -> Self { unsafe {
        extern "C" { fn native_java_random_create_default() -> crate::native_java_random_abi::RandomReference; }
        Self::from_owned(native_java_random_create_default())
    } }
}
