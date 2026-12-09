// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AndroidX arch-core internal collections, linked once in its APK.
mod safe_iterable_map;
mod fast_safe_iterable_map;
pub use safe_iterable_map::{Entry,Iter,SafeIterableMap};
pub use fast_safe_iterable_map::FastSafeIterableMap;
