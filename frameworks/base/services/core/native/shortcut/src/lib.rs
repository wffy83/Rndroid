// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Android 14 ShortcutService authority.

#![allow(missing_docs)]

#[cfg(target_os = "android")]
use native_framework::native_array_set;
#[cfg(native_services_image)]
use native_framework::native_array_map;

#[cfg(not(native_services_image))]
extern crate self as native_shortcut_state;

mod authority;
mod bitmap;
mod environment;
mod model;
mod persistence;
mod pin;
mod runtime;
#[cfg(target_os = "android")]
mod intent;
#[cfg(target_os = "android")]
pub use intent::ShortcutIntent;
// Host state samples retain their existing non-platform input type; they do not execute or
// validate the Android manifest/Parcelable path and are not a phone compatibility fallback.
#[cfg(not(target_os = "android"))]
pub type ShortcutIntent = model::IntentSpec;
#[cfg(target_os = "android")]
pub type ShortcutCategories = native_array_set::Utf16StringSet;
#[cfg(not(target_os = "android"))]
pub type ShortcutCategories = std::collections::BTreeSet<String>;
#[cfg(target_os = "android")]
pub type ShortcutStringMap<T> = native_array_map::ArrayMap<String, T>;
#[cfg(not(target_os = "android"))]
pub type ShortcutStringMap<T> = std::collections::BTreeMap<String, T>;

pub use authority::{
    ShortcutAuthority,
    ShortcutAuthorityDependencies,
    ShortcutConfiguration,
};
#[cfg(not(native_services_image))]
pub use authority::ShortcutObserver;
#[cfg(target_os = "android")]
pub use authority::{ShortcutPackageListener, ShortcutChangeCallback};
pub use environment::{
    AppSearchShortcutStore,
    BitmapCodec,
    ShortcutEnvironment,
    ShortcutFileIntegrity,
    ShortcutBootHooks,
};
#[cfg(not(native_services_image))]
pub use environment::{
    ForegroundExecutor,
    ManifestShortcutSnapshot,
};
pub use model::*;
#[cfg(not(native_services_image))]
pub use persistence::{
    ShortcutPaths,
    ShortcutStoreDiagnostic,
};
pub use pin::{
    PinRequestState,
    PinResultCallback,
};
#[cfg(not(native_services_image))]
pub use pin::{
    PinConfirmation,
    PreparedPinRequest,
};
#[cfg(not(native_services_image))]
pub use runtime::ShortcutRuntime;
