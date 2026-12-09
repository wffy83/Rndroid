// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ICUBinary.mapFile's actual FileInputStream/FileChannel/System.err path.
use native_icu_binary_abi::{MapFileResult, Failure};
use native_file_input_stream_abi as fis;
use native_file_channel_abi as fc;
use native_direct_buffer_abi as buffer;
use native_io_utils_abi as io;
use native_system_output_abi as system;
use native_throwable_text_abi as text;
use std::{cell::UnsafeCell, ffi::c_void, ptr};

enum Caught<'a> { Open(&'a fis::OpenResult), Channel(i32, &'a Failure), Close(&'a Failure) }
struct Formatting<'a> { error: Caught<'a>, rendered: UnsafeCell<Option<text::TextResult>> }
impl Drop for Formatting<'_> {
    fn drop(&mut self) {
        if let Some(text) = self.rendered.get_mut().take() {
            unsafe { text::native_throwable_text_release(text); }
        }
    }
}
unsafe extern "C" fn format(context: *const c_void) -> system::Formatted {
    let context = &*context.cast::<Formatting<'_>>();
    let rendered = match &context.error {
        Caught::Open(error) => fis::native_file_input_stream_open_error_text(*error),
        Caught::Channel(code, failure) => fc::native_file_channel_error_text(*code, *failure),
        Caught::Close(failure) => fis::native_file_input_stream_close_error_text(*failure),
    };
    let code = match rendered.code {
        0 => system::FormatCode::Complete,
        1 => system::FormatCode::UnsupportedReadout,
        2 => system::FormatCode::Allocation,
        _ => system::FormatCode::InvalidNativeText,
    };
    // The synchronous concrete stream borrows this text. Its storage is released by the
    // outer call frame, without allocating a second ownership carrier during formatting.
    let formatted = system::Formatted {
        text: system::Text { units: rendered.units, length: rendered.length,
            context: ptr::null_mut(), release: None },
        failure: system::Failure::success(), code,
    };
    let previous = (*context.rendered.get()).replace(rendered);
    if let Some(previous) = previous { text::native_throwable_text_release(previous); }
    formatted
}
unsafe fn print(error: Caught<'_>) -> MapFileResult {
    let context = Formatting { error, rendered: UnsafeCell::new(None) };
    let stream = system::native_system_output_acquire(true);
    // Do not format before invocation: a null receiver never invokes toString, ordinary
    // PrintStream formats before its lock, Android LoggingPrintStream inside its lock.
    let result = system::native_system_output_object(stream,
        (&context as *const Formatting<'_>).cast(), format, true);
    system::native_system_output_release(stream);
    match result {
        system::CallResult::Complete => MapFileResult::Mapped(ptr::null()),
        failure => MapFileResult::Output(failure),
    }
}
unsafe fn discard(failure: Failure) {
    if !failure.payload.is_null() { failure.destroy.expect("original error owner")(failure.payload); }
}
unsafe fn release_file(stream: *const c_void, channel: *const c_void) {
    // External channel retains its parent; release it before releasing the local stream.
    fc::native_file_channel_release(channel);
    fis::native_file_input_stream_release(stream);
}

/// # Safety
/// path follows the original FIS borrowed UTF-16 contract. Results transfer all references;
/// Cleaner outcomes require the original abnormal cleanup protocol, not a local IO fallback.
#[no_mangle]
pub unsafe extern "C" fn native_icu_binary_map_file(path: *const u16, length: usize) -> MapFileResult {
    let opened = fis::native_file_input_stream_open(path, length);
    if opened.code != 0 {
        let catches = if opened.code == 2 { true } else if opened.code == 4 {
            let mut view = std::mem::MaybeUninit::uninit();
            io::native_io_utils_view(opened.io_error, view.as_mut_ptr());
            view.assume_init().kind == 1 // Original IoBridge FileNotFound, never policy failure.
        } else { false };
        if !catches { return MapFileResult::Open(opened); }
        let result = print(Caught::Open(&opened));
        if !opened.io_error.is_null() { io::native_io_utils_release(opened.io_error); }
        return result;
    }
    let mut allocation = 0;
    let channel = fis::native_file_input_stream_channel(opened.stream, &mut allocation);
    if allocation != 0 {
        // getChannel is outside the original inner try/finally: do not invent explicit close.
        return MapFileResult::ChannelAllocation { stream: opened.stream, code: allocation };
    }
    let size = fc::native_file_channel_size(channel);
    let mapped = if size.code == 0 {
        fc::native_file_channel_map_buffer_readonly(channel, 0, size.value)
    } else { fc::MapResult { buffer: ptr::null(), code: size.code, failure: size.failure } };
    if mapped.code == 12 {
        return MapFileResult::Cleaner { failure: mapped.failure, stream: opened.stream,
            channel, prior: Failure::success() };
    }
    // A close failure replaces either a successful mapping or an earlier size/map failure.
    let close = fis::native_file_input_stream_close(opened.stream);
    if !close.payload.is_null() {
        discard(mapped.failure);
        if !mapped.buffer.is_null() {
            let cleanup = buffer::native_direct_buffer_release(mapped.buffer);
            if !cleanup.payload.is_null() {
                return MapFileResult::Cleaner { failure: cleanup, stream: opened.stream, channel, prior: close };
            }
        }
        let result = print(Caught::Close(&close));
        discard(close);
        release_file(opened.stream, channel);
        return result;
    }
    let result = match mapped.code {
        0 => MapFileResult::Mapped(mapped.buffer),
        1 | 2 | 3 | 4 | 11 => {
            let result = print(Caught::Channel(mapped.code, &mapped.failure));
            discard(mapped.failure);
            result
        }
        code => MapFileResult::Channel { code, failure: mapped.failure },
    };
    release_file(opened.stream, channel);
    result
}
