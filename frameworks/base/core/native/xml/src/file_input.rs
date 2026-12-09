// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/Xml.java
// Copyright (C) 2007 The Android Open Source Project

//! The two existing references to one canonical Core FileInputStream accepted by Xml.
//! The sealed boundary cannot pair an arbitrary descriptor with another reader.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use super::file_stream;
use std::{ffi::c_void, io::Read};
mod sealed {
    pub trait File {}
}
/// Same stream/cursor operations needed by Xml's existing pread and KXml paths.
pub trait FileInput: sealed::File + Read + 'static {
    /// Borrows this same stream's descriptor throughout the synchronous pread.
    fn descriptor(&self) -> *const c_void;
    /// Original shared bulk read, preserving EOF and the owning producer error.
    fn read_bytes(&self, bytes: &mut [u8]) -> Result<i32, file_stream::Error>;
    /// Original available() used by StreamDecoder.inReady, without consuming bytes.
    fn available(&self) -> Result<i32, file_stream::Error>;
    /// Retains the same stream, without taking the caller's close duty.
    fn shared(&self) -> Box<dyn FileInput>;
    /// The actual same stream argument for CoreOj's sole InputStreamReader.
    #[cfg(target_os = "android")]
    fn xml_input(&self) -> std::rc::Rc<dyn native_core_libart::native_kxml::parser::ByteInput> {
        std::rc::Rc::new(native_core_oj::native_input_stream_reader::XmlByteInput(self.core_input()))
    }
    /// Same actual stream for FastData's canonical bulk array calls.
    #[cfg(target_os = "android")]
    fn core_input(&self) -> std::sync::Arc<dyn native_core_oj::native_buffered_input_stream::InputStream>;
}
macro_rules! file {
    ($stream:ty, $scoped:ty) => {
        impl sealed::File for $stream {}
        impl FileInput for $stream {
            fn descriptor(&self) -> *const c_void {
                self.borrowed_descriptor()
            }
            fn read_bytes(&self, bytes: &mut [u8]) -> Result<i32, file_stream::Error> {
                <$stream>::read(self, bytes)
            }
            fn available(&self) -> Result<i32, file_stream::Error> {
                <$stream>::available(self)
            }
            fn shared(&self) -> Box<dyn FileInput> {
                Box::new(self.clone())
            }
            #[cfg(target_os = "android")]
            fn core_input(&self) -> std::sync::Arc<dyn native_core_oj::native_buffered_input_stream::InputStream> {
                std::sync::Arc::new(self.clone())
            }
        }
        impl sealed::File for $scoped {}
        impl FileInput for $scoped {
            fn descriptor(&self) -> *const c_void {
                self.0.borrowed_descriptor()
            }
            fn read_bytes(&self, bytes: &mut [u8]) -> Result<i32, file_stream::Error> {
                self.0.read(bytes)
            }
            fn available(&self) -> Result<i32, file_stream::Error> {
                self.0.available()
            }
            fn shared(&self) -> Box<dyn FileInput> {
                Box::new(self.0.clone())
            }
            #[cfg(target_os = "android")]
            fn core_input(&self) -> std::sync::Arc<dyn native_core_oj::native_buffered_input_stream::InputStream> {
                std::sync::Arc::new(self.0.clone())
            }
        }
    };
}
file!(file_stream::FileInputStream, file_stream::ScopedInput);
