// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Host SDK view of the original core-oj product.
//! Existing class state remains in its unique Host providers; this root holds the API producers.

/// Same original Integer parser and NumberFormatException owner used by Rect restore.
pub extern crate native_integer_sdk_owner;

/// The same core-oj CompletableFuture owner for the existing Runtime integration tests.
pub extern crate native_completable_future;

/// Original Throwable API transport producer.
pub extern crate native_throwable_sdk_owner;
/// Original File API transport producer.
pub extern crate native_file_sdk_owner;
/// Original LocalDateTime API transport producer.
pub extern crate native_java_time_sdk_owner;
/// Canonical stateless LocalDateTime algorithm, using the same Host TimeZone/ICU providers.
pub extern crate native_java_time;
