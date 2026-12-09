// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FastXmlSerializer owner. Android uses its canonical Core stream/Writer
//! objects. The pre-existing exclusive Host value-output implementation remains
//! partial and is not represented as a complete Host Java-IO class.

#[cfg(not(native_framework_libcore))]
extern crate self as native_fast_xml_serializer;

#[cfg(target_os="android")]
#[path="fast_serializer_android.rs"]
mod implementation;
#[cfg(not(target_os="android"))]
#[path="fast_serializer_host.rs"]
mod implementation;
pub use implementation::{Error,FastXmlSerializer};
#[cfg(target_os="android")]
pub use implementation::Utf8Serializer;
#[cfg(not(target_os="android"))]
/// The existing exclusive Host value-output facade; Host Java-IO remains partial.
pub type Utf8Serializer<'a> = implementation::FastXmlSerializer<'a>;
