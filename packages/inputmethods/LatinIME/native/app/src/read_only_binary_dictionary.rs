// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/latin/ReadOnlyBinaryDictionary.java
// Copyright (C) 2013 The Android Open Source Project

//! Original ReadOnlyBinaryDictionary construction/validity and write-lock close.
//! Its prediction/read-lock APIs are not fabricated for the lifecycle consumer.
use super::{binary_dictionary::BinaryDictionary, dictionary_facilitator::Dictionary};
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;

pub(crate) struct ReadOnlyBinaryDictionary {
    // Original final mBinaryDictionary remains the same object after close.
    binary: BinaryDictionary,
    write_lock: parking_lot::ReentrantMutex<()>,
}
impl ReadOnlyBinaryDictionary {
    pub(crate) fn new(path: Vec<u16>, offset: i64, length: i64,
        full_edit_distance: bool, locale: Option<LocaleValue>, dictionary_type: &'static str)
        -> Result<Self, CallbackFailure> {
        // Original ReentrantReadWriteLock field init precedes the binary ctor;
        // only actual writer operations are implemented by this component batch.
        let write_lock = parking_lot::ReentrantMutex::new(());
        let binary = BinaryDictionary::open(path, offset, length, full_edit_distance,
            locale, dictionary_type, false)?;
        Ok(Self { binary, write_lock })
    }
    pub(crate) fn valid(&self) -> bool { self.binary.valid() }
}
impl Dictionary for ReadOnlyBinaryDictionary {
    fn close(&self) -> Result<(), CallbackFailure> {
        let _write = self.write_lock.lock();
        self.binary.close();
        Ok(())
    }
}
