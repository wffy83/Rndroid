// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! The resource-bundle operation's explicit output/error/cleanup boundary.
//! Loader recursion joins its temporary references here; this is not a global
//! finalizer, and no Reader/Data/Cleaner failure is discarded by Drop.

use super::{
    lookup::{Error, Lookup},
    nodes::{Cleanup, Link},
};
use native_icu_resource_reader_abi as reader;
use native_icu_ulocale_abi as locale;
use std::{ffi::c_void, ptr};

#[must_use]
pub(super) struct Outcome {
    pub node: Link,
    pub error: Option<Error>,
    pub text: Option<Vec<u16>>,
    cleanup: Cleanup,
    opens: Vec<*mut c_void>,
    next_open: usize,
    locales: Vec<*mut c_void>,
    next_locale: usize,
}
impl Outcome {
    pub fn for_node_release(node: Link) -> Self {
        let mut outcome = Self::new();
        outcome.cleanup.nodes.push(node);
        outcome
    }
    pub fn new() -> Self {
        Self {
            node: ptr::null(),
            error: None,
            text: None,
            cleanup: Cleanup::default(),
            opens: Vec::new(),
            next_open: 0,
            locales: Vec::new(),
            next_locale: 0,
        }
    }

    /// Transfers an original Reader Open result into this operation before any
    /// root construction, alias loading, or other fallible consumer work begins.
    pub fn own_open(&mut self, opened: *mut c_void) {
        self.opens.push(opened);
    }
    pub fn own_locale(&mut self, result: *mut c_void) {
        self.locales.push(result);
    }

    /// Turns a Lookup's borrowed result into one owned reference for its caller,
    /// and keeps every unselected/racing node alive until explicit cleanup.
    /// Both success and error join the same original unwind/release boundary.
    pub fn finish_lookup(
        &mut self,
        mut lookup: Lookup,
        value: Result<Link, Error>,
    ) -> Result<Link, Error> {
        let value = value.map(|node| lookup.take_result(node));
        self.cleanup.nodes.append(&mut lookup.cleanup.nodes);
        self.cleanup.readers.append(&mut lookup.cleanup.readers);
        value
    }

    pub fn finish(&mut self, value: Result<Link, Error>) {
        assert!(
            self.node.is_null() && self.error.is_none(),
            "bundle result is finished once"
        );
        match value {
            Ok(node) => self.node = node,
            Err(error) => self.error = Some(error),
        }
    }
    pub fn finish_text_lookup(
        &mut self,
        mut lookup: Lookup,
        value: Result<Option<Vec<u16>>, Error>,
    ) -> Result<Option<Vec<u16>>, Error> {
        self.cleanup.nodes.append(&mut lookup.cleanup.nodes);
        self.cleanup.readers.append(&mut lookup.cleanup.readers);
        value
    }
    pub fn take_node(&mut self) -> Link {
        std::mem::replace(&mut self.node, ptr::null())
    }

    pub unsafe fn take_data_error(&mut self) -> *mut c_void {
        match &self.error {
            Some(Error::ReaderOpen(opened)) => {
                reader::native_icu_resource_reader_take_data(*opened)
            }
            Some(Error::ULocale(result)) => locale::native_icu_ulocale_take_data_error(*result),
            _ => ptr::null_mut(),
        }
    }

    /// Must be called only after execution has finished; after each returned
    /// failure the caller performs the original Cleaner/Runtime action before
    /// asking for the next release. A failed action is not a resource miss.
    pub unsafe fn cleanup_next(&mut self) -> Option<reader::Failure> {
        while let Some(opened) = self.opens.get(self.next_open).copied() {
            // A root-table/consumer failure may have left a valid reader in its
            // Open result. Take it too; do not only drain discarded candidates.
            let unused = reader::native_icu_resource_reader_take(opened);
            if !unused.is_null() {
                self.cleanup.readers.push(unused);
            }
            let mut failure = reader::Failure::success();
            if reader::native_icu_resource_reader_cleanup_next(opened, &mut failure) {
                return Some(failure);
            }
            self.next_open += 1;
        }
        while let Some(result) = self.locales.get(self.next_locale).copied() {
            let mut failure = reader::Failure::success();
            if locale::native_icu_ulocale_cleanup_next(result, &mut failure) {
                return Some(failure);
            }
            self.next_locale += 1;
        }
        self.cleanup.next()
    }

    /// Check ALL nested results first. Releasing some and then returning false
    /// could otherwise leave reader_error() pointing into a freed Open result.
    pub unsafe fn drained(&self) -> bool {
        self.node.is_null()
            && self.cleanup.is_empty()
            && self
                .opens
                .iter()
                .all(|opened| reader::native_icu_resource_reader_result_drained(*opened))
            && self
                .locales
                .iter()
                .all(|result| locale::native_icu_ulocale_result_drained(*result))
    }

    /// Caller checks drained() while exclusively owning this result. No load,
    /// reference transfer or callback may interleave that check and destruction.
    pub unsafe fn release_opens(&mut self) {
        assert!(
            self.drained(),
            "bundle result still owns output/data/cleanup references"
        );
        // Metadata is consumed too; never leave a borrowed ReaderOpen pointer
        // accessible after the owned nested results have been destroyed.
        self.error = None;
        for opened in self.opens.drain(..) {
            assert!(
                reader::native_icu_resource_reader_result_release(opened),
                "prechecked Reader Open release"
            );
        }
        for result in self.locales.drain(..) {
            assert!(
                locale::native_icu_ulocale_result_release(result),
                "prechecked ULocale release"
            );
        }
    }
}
