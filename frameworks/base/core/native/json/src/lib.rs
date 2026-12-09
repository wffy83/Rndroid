// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.util streaming JSON classes, inside the shared Framework.
#![deny(missing_docs)]
pub mod writer;
#[cfg(not(native_framework_libcore))]
pub use writer::JsonWriter;
/// Original buffered streaming JSON reader.
pub mod reader;
#[cfg(not(native_framework_libcore))]
pub use reader::JsonReader;
