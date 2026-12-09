// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Thin Native artifact for the selected original core-libart.jar owners.
//! No state, dispatch registry or implementation is introduced by this root.

/// Existing Handler SDK types shared by original platform artifacts through this product.
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
pub extern crate native_handler_runtime;
/// Existing same-object Monitor SDK; the original ART Native monitor remains the authority.
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
pub extern crate native_monitor_client;
/// Existing Throwable SDK and CallbackFailure conversion over the original CoreOj C supply.
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
pub extern crate native_throwable_sdk;

/// Original VMRuntime's lazy SDK-version field, once in this core-libart artifact.
#[cfg(target_os = "android")]
#[path = "../../../../libart/native/vm_runtime/src/sdk_version.rs"]
pub mod native_vm_runtime_sdk_version;

/// Original libcore.util.FP16 half-bit conversion in the same Core artifact.
#[cfg(not(target_os = "android"))]
pub extern crate native_fp16;
#[cfg(target_os = "android")]
#[path = "../../../../luni/native/fp16/src/lib.rs"]
pub mod native_fp16;

/// Original native_zone_info owner in this jar.
#[cfg(not(target_os = "android"))]
pub extern crate native_zone_info;
#[cfg(target_os = "android")]
#[path = "../../../../luni/native/zone_info/src/lib.rs"]
pub mod native_zone_info;

/// Original native_io_utils owner in this jar.
#[cfg(target_os = "android")]
#[path = "../../../../luni/native/io_utils/src/lib.rs"]
pub mod native_io_utils;

/// Original libcore.io.Streams utilities; each stream retains its own owner.
#[cfg(target_os = "android")]
#[path = "../../../../luni/native/streams/src/lib.rs"]
pub mod native_streams;

/// Original native_block_guard_os owner in this jar.
#[cfg(target_os = "android")]
#[path = "../../../../luni/native/block_guard_os/src/lib.rs"]
pub mod native_block_guard_os;

/// Original native_close_guard owner in this jar.
#[cfg(not(target_os = "android"))]
pub extern crate native_close_guard;
#[cfg(target_os = "android")]
#[path = "../../../../dalvik/native/close_guard/src/lib.rs"]
pub mod native_close_guard;

/// Original KXml owners from core-libart.jar, shared through this artifact.
#[cfg(target_os = "android")]
#[path = "../../../../xml/native/kxml/src/lib.rs"]
pub mod native_kxml;

/// Original native_io_tracker owner in this jar.
#[cfg(target_os = "android")]
#[path = "../../../../luni/native/io_tracker/src/lib.rs"]
pub mod native_io_tracker;

/// Original LocaleData tag cache, shared once across the CoreOj/Libart Rust product edge.
#[cfg(native_icu_date_core)]
#[path = "../../../../luni/native/locale_data/src/owner.rs"]
pub mod native_locale_data;
/// Original SimpleDateFormatData cache, shared once by its original core-libart product.
#[cfg(native_icu_date_core)]
#[path = "../../../../luni/native/simple_date_format_data/src/lib.rs"]
pub mod native_simple_date_format_data;

/// Original DecimalFormatData cache, shared once by its original core-libart product.
#[cfg(native_icu_date_core)]
#[path = "../../../../luni/native/decimal_format_data/src/owner.rs"]
pub mod native_decimal_format_data;

/// Original CaseMapper implementation, shared by JarFile and String SDK readers.
#[cfg(native_core_case_mapper)]
#[path = "../../../../libart/native/case_mapper/src/owner.rs"]
pub mod native_case_mapper;

/// Original String case-method SDK facade over this same CaseMapper owner.
#[cfg(native_core_case_mapper)]
#[path = "../../../../libart/native/case_mapper/src/typed_sdk_owner.rs"]
pub mod native_string_case_sdk_owner;

// Same original shared artifact; package owners are not separate installed DSOs.
#[cfg(target_os = "android")]
#[path = "../../../../libart/native/string_factory/src/owner.rs"]
pub mod native_string_factory_owner;
/// Original libcore.util.CharsetUtils, shared by String through this product's metadata.
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
pub mod native_charset_utils {
    pub use ::native_charset_utils::{Utf8EncodeError, to_utf8_bytes};
}

/// Original CharsetUtils UTF-8 conversion on the resident platform-string engine.
#[cfg(all(target_os = "android", native_framework_libcore))]
#[path = "../../../../luni/native/charset_utils/src/lib.rs"]
pub mod native_charset_utils;
/// Original android.system.ErrnoException and its native message formatting.
#[cfg(native_framework_libcore)]
#[path = "../../../../luni/native/errno_exception/src/errno_exception.rs"]
pub mod native_errno_exception_message;

/// Original checked XmlPullParserException(String) owner in core-libart.jar.
#[cfg(target_os = "android")]
#[path = "../../../../xml/native/xml_pull_parser_exception/src/lib.rs"]
pub mod native_xml_pull_parser_exception;
