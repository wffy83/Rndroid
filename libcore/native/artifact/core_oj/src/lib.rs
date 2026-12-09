// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Device CoreOj and CoreLibart owner modules linked into Framework.
//! Each module retains its original state and lifecycle.

#[path = "../../core_libart/src/lib.rs"]
pub mod native_core_libart;

/// Original PrintStream owner in the same core-oj artifact.
#[cfg(target_os = "android")]
#[path = "../../../../ojluni/native/print_stream/src/owner.rs"]
pub mod native_print_stream;
/// Original java.util.HashSet, with its own same-Core HashMap backing header.
#[path = "../../../../ojluni/native/hash_set/src/lib.rs"]
pub mod native_hash_set;

/// The same opaque reference contract already used by this artifact's Thread/Future owners.
/// This reexport adds no Android owner, registry, or reference implementation.
#[cfg(all(native_core_shared_owners, not(native_framework_libcore)))]
pub extern crate native_application_abi;

/// Platform reference and explicitly shared lease types.
#[cfg(all(native_core_shared_owners, native_framework_libcore))]
pub mod native_application_abi {
    pub use ::native_application_abi::{
        Reference, SharedReference,
    };
}

/// Original Long API owner in core-oj, not an APP-side implementation.
#[cfg(native_core_shared_owners)]
pub use crate::native_long_sdk_owner;

/// Original java.io.StringWriter objects and UTF-16 buffers, once in core-oj.
#[cfg(native_core_shared_owners)]
pub use crate::native_string_writer;

/// Original native_java_time owner in this jar.
pub use crate::native_java_time;

/// Original native_time_zone owner in this jar.
#[path = "../../../../ojluni/native/timezone/src/lib.rs"]
pub mod native_time_zone;

/// Original native_file_path_owner owner in this jar.
#[path = "../../../../ojluni/native/file/src/path.rs"]
pub mod native_file_path_owner;
/// Original File path public client, sharing this CoreOj artifact's same File owner.
#[cfg(not(native_framework_libcore))]
pub extern crate native_file_path_client;

/// Original File path and operation error types.
#[cfg(native_framework_libcore)]
pub mod native_file_path_client {
    pub use ::native_file_path_client::{
        FilePath, OperationError,
    };
}

/// Original native_file_sdk_owner owner in this jar.
#[path = "../../../../ojluni/native/file/src/sdk_owner.rs"]
pub mod native_file_sdk_owner;
/// Original UNIXProcess child pipes and shared cached reaper in this jar.
#[cfg(target_os = "android")]
#[path = "../../../../ojluni/native/unix_process/src/lib.rs"]
pub mod native_unix_process;
/// Original native_file_input_stream owner in this jar.
#[path = "../../../../ojluni/native/file_input_stream/src/owner.rs"]
pub mod native_file_input_stream;
/// Original java.nio direct-buffer allocator, shared by all mapped views.
pub use crate::native_direct_buffer_owner as native_direct_buffer;
/// Original sun.nio.ch cached FileChannel implementation.
#[path = "../../../../ojluni/native/file_channel/src/owner.rs"]
pub mod native_file_channel;

/// Original native_file_output_stream owner in this jar.
#[path = "../../../../ojluni/native/file_output_stream/src/owner.rs"]
pub mod native_file_output_stream;
/// Original native_buffered_input_stream owner in this jar.
#[path = "../../../../ojluni/native/buffered_input_stream/src/owner.rs"]
pub mod native_buffered_input_stream;
/// Original ByteArrayOutputStream buffer/count owner inside this same jar.
#[cfg(target_os = "android")]
#[path = "../../../../ojluni/native/byte_array_output_stream/src/lib.rs"]
pub mod native_byte_array_output_stream;

/// Original native_buffered_output_stream owner in this jar.
#[path = "../../../../ojluni/native/buffered_output_stream/src/owner.rs"]
pub mod native_buffered_output_stream;
/// Original native_file_descriptor owner in this jar.
pub use crate::native_file_descriptor;

/// Pure original System API transport; the canonical fields remain in their owner.
#[cfg(not(native_framework_libcore))]
pub extern crate native_system_sdk;

/// Original native_throwable_text owner in this jar.
pub use crate::native_throwable_text;

/// Original native_throwable_sdk_owner owner in this jar.
pub use crate::native_throwable_sdk_owner;

/// Original Double/Float and FloatingDecimal owner within this core-oj artifact.
pub use crate::native_floating_decimal;
/// Canonical Integer/Long decimal algorithm already consumed by this core-oj owner.
#[cfg(not(native_framework_libcore))]
pub extern crate native_decimal_parse;

/// The original stateless parser shared by Framework and Services.
#[cfg(native_framework_libcore)]
#[path = "../../../../ojluni/native/integer/src/lib.rs"]
pub mod native_decimal_parse;

/// Original Integer.parseInt SDK backed by this product’s decimal parser.
pub use crate::native_integer_sdk_owner;
/// Original Float.parseFloat SDK with the same NumberFormatException owner.
#[path = "../../../../ojluni/native/floating_decimal/src/typed_sdk_owner.rs"]
pub mod native_float_parse_sdk_owner;
/// Original Pattern.matches SDK over the existing shared ICU regex peer.
#[path = "../../../../ojluni/native/regex/src/owner.rs"]
pub mod native_regex_sdk_owner;

pub use crate::native_integer_hash_map;
/// Original resident and MAIN ArrayList families, both instantiated only in CoreOj.
pub use crate::native_array_list;
/// Original Character operations over the same existing ICU character-data peer.
#[cfg(native_core_shared_owners)]
pub use crate::native_character_client as native_character;
/// Original selected java.lang.Math operation, owned by this same CoreOj product.
#[cfg(native_core_shared_owners)]
pub use crate::native_java_math;
/// Original ThreadLocalRandom class state, shared only by this core-oj product.
#[path = "../../../../ojluni/native/thread_local_random/src/lib.rs"]
pub mod native_thread_local_random;

/// Original Formatter instance behavior remains in core-oj; platform consumers borrow its
/// Rust metadata rather than folding a second implementation into Framework.
#[path = "../../../../ojluni/native/formatter/src/string_argument.rs"]
pub mod native_formatter_string_argument;

/// Original mutable StringBuilder/Appendable carrier for shared CaseMap callers.
pub use crate::native_string_builder;
pub use crate::native_java_lang_object;
/// Original String methods; CharsetUtils is borrowed from the shared CoreLibArt owner.
#[cfg(target_os = "android")]
#[path = "../../../../ojluni/native/string/src/lib.rs"]
pub mod native_java_lang_string;

/// Original Calendar class cache, shared once by this core-oj product.
#[cfg(native_icu_date_core)]
#[path = "../../../../ojluni/native/calendar/src/owner.rs"]
pub mod native_calendar;
/// Original GregorianCalendar owner in this same product.
#[cfg(native_icu_date_core)]
#[path = "../../../../ojluni/native/gregorian_calendar/src/owner.rs"]
mod native_gregorian_calendar;
/// Original java.text.DateFormatSymbols cache, shared once in this core-oj product.
#[cfg(native_icu_date_core)]
#[path = "../../../../ojluni/native/date_format_symbols/src/lib.rs"]
pub mod native_java_text_date_format_symbols;
/// Original SimpleDateFormat prototypes and instances, never folded into Framework consumers.
#[cfg(native_icu_date_core)]
#[path = "../../../../ojluni/native/simple_date_format_numeric/src/lib.rs"]
pub mod native_simple_date_format_numeric;

/// Original native_thread_pool_executor owner, shared once by this core product.
#[cfg(native_core_shared_owners)]
pub use crate::native_thread_pool_executor;
/// Same stateless Thread client already used by the original shared TPE Rust factory.
#[cfg(native_core_shared_owners)]
pub use crate::native_thread_pool_executor::native_thread_client;

/// Original java.io.PrintWriter owner, concrete StringWriter stack consumer only.
#[path = "../../../../ojluni/native/print_writer/src/lib.rs"]
pub mod native_print_writer;
/// Original StreamEncoder converter and shared Writer monitor in CoreOj.
#[path = "../../../../ojluni/native/stream_encoder/src/owner.rs"]
pub mod native_stream_encoder;
/// Original CharsetEncoder state and its same shared ICU/Throwable suppliers.
pub use crate::native_charset_encoder;
/// Original CharsetDecoder object state; its mature ICU converter stays shared.
pub use crate::native_charset_decoder;
/// Original InputStreamReader and its shared ICU-backed StreamDecoder.
#[cfg(target_os = "android")]
#[path = "../../../../ojluni/native/input_stream_reader/src/lib.rs"]
pub mod native_input_stream_reader;
/// Original WeakHashMap identity-key representation; map instances remain at their owners.
#[path = "../../../../ojluni/native/weak_hash_map/src/lib.rs"]
pub mod native_weak_identity_hash_map;

/// Original Thread owner, with a single identity allocator and same ART Native peer.
#[cfg(native_core_shared_owners)]
pub use crate::native_thread;
/// Original shared FutureTask owner, including its cancel(false) API and Rust Callable.
#[cfg(native_core_shared_owners)]
pub use crate::native_future_task;
/// Original FutureTask result/value lease types, exported by the same CoreOj artifact.
/// Other platform artifacts reuse this existing crate through CoreOj's Rust metadata.
#[cfg(all(native_core_shared_owners, not(native_framework_libcore)))]
pub extern crate native_future_task_abi;

/// Original FutureTask values and callable types.
#[cfg(all(native_core_shared_owners, native_framework_libcore))]
pub mod native_future_task_abi {
    pub use ::native_future_task_abi::{
        Completion, RustCallable, TimeUnit, Value,
    };
}

/// Stateless failure/Handler SDK client metadata already used by this product's owners.
/// Queues, TLS and failure allocations remain in the separate Framework Handler owner.
#[cfg(native_core_shared_owners)]
pub use crate::native_handler_runtime;
/// Stateless Throwable SDK client; original Throwable allocations remain in CoreOj.
#[cfg(all(native_core_shared_owners, not(native_framework_libcore)))]
pub extern crate native_throwable_sdk;

/// Original Throwable operations used by Core consumers.
#[cfg(all(native_core_shared_owners, native_framework_libcore))]
pub mod native_throwable_sdk {
    pub use ::native_throwable_sdk::{
        CatchMembership, ConstructorResult, arithmetic_message, array_index_out_of_bounds_message,
        borrowed_readout, callback_failure_from_print_completion, callback_failure_to_string,
        constructor_failure, has_catch_membership, illegal_argument_message, illegal_state_message,
        index_out_of_bounds_failure, index_out_of_bounds_message, io_message, is_exception,
        negative_array_size_message, null_pointer_failure, null_pointer_message,
        number_format_message, out_of_memory_failure, out_of_memory_message,
        print_completion_from_callback_failure, retained_cause, string_index_out_of_bounds_message,
        unsupported_operation_message,
    };
}

/// Original java.text BreakIterator, borrowing the same shared ICU4J owner.
#[cfg(target_os = "android")]
#[path = "../../../../ojluni/native/break_iterator/src/lib.rs"]
pub mod native_break_iterator;

// Selected original owner fragments; no separate shared artifact is created.
pub use crate::native_arrays;
#[path = "../../../../ojluni/native/copy_on_write_array_list/src/lib.rs"]
pub mod native_copy_on_write_array_list;

// Original selected cold component owners in their existing product.
#[cfg(not(target_os = "android"))]
#[path = "../../../../ojluni/native/linked_hash_map/src/lib.rs"]
pub mod native_linked_hash_map;

/// Original Cleaner failed-Runnable disposition, without a GC/queue/thread.
pub use crate::native_sun_misc_cleaner;

#[cfg(native_icu_date_core)]
#[path = "../../../../ojluni/native/calendar/src/week_data.rs"]
mod native_calendar_week_data;
