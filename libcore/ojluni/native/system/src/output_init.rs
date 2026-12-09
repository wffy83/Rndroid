// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! System's initial stdin and enc == null outputs, not completion of the whole initializer.
#![allow(missing_docs)]
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use crate::native_buffered_input_stream_abi as bis;
#[cfg(native_framework_libcore)]
use native_core_oj::native_buffered_output_stream::BufferedOutputStream;
#[cfg(not(native_framework_libcore))]
use native_buffered_output_stream_abi as bos;
#[cfg(not(native_framework_libcore))]
use native_file_descriptor_abi as fd;
#[cfg(not(native_framework_libcore))]
use native_file_input_stream_abi as fis;
#[cfg(native_framework_libcore)]
use native_core_oj::native_file_input_stream::FileInputStream;
#[cfg(not(native_framework_libcore))]
use native_file_output_stream_abi as fos;
#[cfg(native_framework_libcore)]
use native_core_oj::native_file_output_stream::FileOutputStream;
#[cfg(native_core_print_stream)]
use native_core_oj::native_print_stream as ps_calls;
#[cfg(not(native_core_print_stream))]
use native_print_stream_abi as ps_calls;
#[cfg(not(native_framework_libcore))]
use native_print_stream_abi as ps;
#[cfg(native_core_print_stream)]
use native_core_oj::native_print_stream as dispatch;
#[cfg(not(native_core_print_stream))]
use native_print_stream_dispatch_abi as dispatch;
#[cfg(not(native_framework_libcore))]
use native_system_output_abi::{
    native_system_output_reference, native_system_output_release, native_system_output_set,
};
use std::sync::Once;
use std::ffi::c_void;
#[cfg(not(native_framework_libcore))]
use std::ptr;

static INITIALIZED: Once = Once::new();
#[cfg(native_framework_libcore)]
use crate::native_system_input::set_bis as native_system_input_set_bis;
#[cfg(not(native_framework_libcore))]
extern "C" {
    fn native_system_input_set_bis(stream: *const c_void);
}

#[cfg(native_framework_libcore)]
fn descriptor_stream(index: u32) -> FileOutputStream {
    FileOutputStream::from_descriptor(&crate::native_file_descriptor::FileDescriptor::standard(index))
}

#[cfg(not(native_framework_libcore))]
unsafe fn descriptor_stream(index: u32) -> *const c_void {
    let descriptor = fd::native_file_descriptor_standard_acquire(index);
    let stream = fos::native_file_output_stream_borrowed(descriptor);
    fd::native_file_descriptor_release_reference(descriptor);
    stream
}

#[cfg(native_framework_libcore)]
unsafe fn publish(stderr: bool, stream: &FileOutputStream) {
    let buffer = BufferedOutputStream::from_file_sized(stream, 128);
    let output = ps_calls::create_buffered_default(buffer, true);
    publish_print_stream(stderr, output);
}

#[cfg(not(native_framework_libcore))]
unsafe fn publish(stderr: bool, stream: *const c_void) {
    let output = {
        let buffer = bos::native_buffered_output_stream_create(stream, 128);
        let mut error = ps::StreamResult::success();
        // Null charset uses the original lazy default; it does not open a converter or write.
        let output = ps_calls::native_print_stream_create(buffer, true, ptr::null(), &mut error);
        bos::native_buffered_output_stream_release(buffer);
        assert!(
            !output.is_null() && error.kind == 0,
            "default PrintStream constructor contract"
        );
        output
    };
    publish_print_stream(stderr, output);
}

unsafe fn publish_print_stream(stderr: bool, output: *const c_void) {
    let stream = dispatch::native_print_stream_dispatch(output);
    #[cfg(native_framework_libcore)]
    {
        ps_calls::native_print_stream_release(output);
        crate::native_system_output::publish(stderr, stream);
    }
    #[cfg(not(native_framework_libcore))]
    {
        let reference = native_system_output_reference(stream);
        ps_calls::native_print_stream_release(output);
        native_system_output_set(stderr, reference);
        native_system_output_release(reference);
    }
}

/// Executes the selected default-stream portion of System's one-time static initialization.
///
/// # Safety
/// The original startup owner must have established the shared main Thread and selected
/// enc == null for BOTH outputs from the real configuration. This is not a fallback for
/// unresolved charset names and does not mark properties or full System ready.
/// Construction has no user callback or I/O; recursive class initialization cannot occur
/// within this selected segment. Later assignments must not reset the completed initializer.
#[no_mangle]
pub unsafe extern "C" fn native_system_streams_initialize_defaults() {
    INITIALIZED.call_once(|| {
        // Original System constructs FIS(in), FOS(out), FOS(err) before any buffer publication.
        #[cfg(native_framework_libcore)]
        let input = FileInputStream::from_descriptor(Some(&crate::native_file_descriptor::FileDescriptor::standard(0)))
            .expect("stdin FIS constructor contract");
        #[cfg(not(native_framework_libcore))]
        let input = {
            let descriptor = fd::native_file_descriptor_standard_acquire(0);
            let input = fis::native_file_input_stream_borrowed(descriptor);
            fd::native_file_descriptor_release_reference(descriptor);
            assert!(input.code == 0 && !input.stream.is_null(), "stdin FIS constructor contract");
            input
        };
        let out = descriptor_stream(1);
        let err = descriptor_stream(2);
        let mut error = 0;
        #[cfg(native_framework_libcore)]
        let raw_input = input.as_raw();
        #[cfg(not(native_framework_libcore))]
        let raw_input = input.stream;
        let buffer = bis::native_buffered_input_stream_create_file_sized(raw_input, 128, &mut error);
        assert!(
            !buffer.is_null() && error == 0,
            "stdin BIS constructor contract"
        );
        native_system_input_set_bis(buffer);
        bis::native_buffered_input_stream_release(buffer);
        #[cfg(native_framework_libcore)]
        {
            publish(false, &out);
            publish(true, &err);
            drop(input);
        }
        #[cfg(not(native_framework_libcore))]
        {
            publish(false, out);
            publish(true, err);
        }
        #[cfg(not(native_framework_libcore))]
        {
            fis::native_file_input_stream_release(input.stream);
            fos::native_file_output_stream_release(out);
            fos::native_file_output_stream_release(err);
        }
    });
}
