// Copyright (C) 2010 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original final Coder member, sharing the existing two concrete implementations.
use crate::native_android_util_base64::{bytes::Fault, ByteArray, Coder, CoderState, Decoder, Encoder};
pub(super) enum Codec {
    Encode(Encoder),
    Decode(Decoder),
}
impl Codec {
    pub(super) fn new(flags: i32, encode: bool) -> Self {
        if encode {
            Self::Encode(Encoder::new(flags, None))
        } else {
            Self::Decode(Decoder::new(flags, None))
        }
    }
    pub(super) fn fields(&self) -> &CoderState {
        match self {
            Self::Encode(e) => e.fields(),
            Self::Decode(d) => d.fields(),
        }
    }
    pub(super) fn fields_mut(&mut self) -> &mut CoderState {
        match self {
            Self::Encode(e) => e.fields_mut(),
            Self::Decode(d) => d.fields_mut(),
        }
    }
    pub(super) fn max_output_size(&self, length: i32) -> i32 {
        match self {
            Self::Encode(e) => e.max_output_size(length),
            Self::Decode(d) => d.max_output_size(length),
        }
    }
    pub(super) fn process(
        &mut self,
        input: Option<&ByteArray>,
        offset: i32,
        length: i32,
        finish: bool,
    ) -> Result<bool, Fault> {
        match self {
            Self::Encode(e) => e.process_data(input, offset, length, finish),
            Self::Decode(d) => d.process_data(input, offset, length, finish),
        }
    }
}
pub(super) fn null_input(method: &str) -> native_handler_runtime::CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(
        &format!("Attempt to invoke virtual method '{method}' on a null object reference")
            .encode_utf16()
            .collect::<Vec<_>>(),
    ))
}
pub(super) fn copy_failure(
    error: crate::native_byte_array_storage::CopyError,
) -> native_handler_runtime::CallbackFailure {
    match error{
        crate::native_byte_array_storage::CopyError::NullSource=>native_throwable_sdk::null_pointer_message(Some(
            &"src == null".encode_utf16().collect::<Vec<_>>())),
        crate::native_byte_array_storage::CopyError::Bounds{source,source_position,target,target_position,count}=>
            native_throwable_sdk::array_index_out_of_bounds_message(Some(&format!(
                "src.length={source} srcPos={source_position} dst.length={target} dstPos={target_position} length={count}")
                .encode_utf16().collect::<Vec<_>>())),
    }
}
