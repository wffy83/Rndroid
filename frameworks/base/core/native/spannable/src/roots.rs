// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Text owns its actual buffer and spans. Ordinary reads do not publish or
//! traverse a support graph. Only escaping callbacks acquire their targets.
use super::{InputFilter, TextRef};
use native_application_abi::{SourceLease, fields::{CallbackBorrow, CallbackSource}};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// An independent API array accepts each actual callback target before use.
#[derive(Clone)]
pub struct FilterArrayLease { array: Arc<[Option<Arc<dyn InputFilter>>]>, sources: Vec<Option<CallbackSource>> }
impl FilterArrayLease {
    /// Accepts every real callback source for an independent same-array output.
    pub fn new(array: Arc<[Option<Arc<dyn InputFilter>>]>) -> Result<Self, CallbackFailure> {
        let mut sources = Vec::new();
        sources.try_reserve_exact(array.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for filter in array.iter() {
            let result = filter.as_ref().map(|filter|
                super::require_source(filter.has_source_root(), filter.source_root()?)).transpose();
            match result {
                Ok(source) => sources.push(source.flatten()),
                Err(error) => return Err(error),
            }
        }
        Ok(Self { array, sources })
    }
    /// Invokes an element under its already accepted source; failures retain both.
    pub fn call<R>(&self, index: usize, operation: impl FnOnce(&Arc<dyn InputFilter>,
        &CallbackBorrow<'_>) -> Result<R, CallbackFailure>) -> Result<R, CallbackFailure> {
        let filter = self.array.get(index).and_then(Option::as_ref)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source = self.sources.get(index).and_then(Option::as_ref).cloned()
            .unwrap_or_else(|| data_source(filter));
        let borrow = unsafe { CallbackBorrow::from_source(Arc::as_ptr(filter) as *const () as usize, &source) };
        operation(filter, &borrow)
    }
    /// Invokes the selected real filter, acquiring only its actual target.
    pub fn call_filter<R>(filter: &Arc<dyn InputFilter>, operation: impl FnOnce(&Arc<dyn InputFilter>, &CallbackBorrow<'_>) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        let source = super::require_source(filter.has_source_root(), filter.source_root()?)?
            .unwrap_or_else(|| data_source(filter));
        let borrow = unsafe { CallbackBorrow::from_source(Arc::as_ptr(filter) as *const () as usize, &source) };
        operation(filter, &borrow)
    }
    /// Borrows the same actual array while all accepted callback targets remain held.
    pub fn array(&self) -> &Arc<[Option<Arc<dyn InputFilter>>]> { &self.array }
}
fn data_source(filter: &Arc<dyn InputFilter>) -> CallbackSource {
    unsafe { CallbackSource::new(SourceLease::Rust(Arc::new(filter.clone())), Vec::new()) }
}
impl std::ops::Deref for FilterArrayLease {
    type Target = [Option<Arc<dyn InputFilter>>];
    fn deref(&self) -> &Self::Target { &self.array }
}

impl TextRef {

}
/// Owns only actual text data. It does not keep a UI owner alive through that
/// owner's private weak watcher/filter. Span/filter outputs acquire separately.
#[derive(Clone)]
pub struct TextLease { text: TextRef }
impl TextLease {
    pub(super) fn new(text: TextRef) -> Self { Self { text } }
    /// Borrows the actual UTF-16 sequence and its original virtual behavior.
    pub fn text(&self) -> &dyn super::Text { self.text.text() }
    /// Clones the actual data reference for storage by its original owner.
    pub fn resident(&self) -> TextRef { self.text.clone() }

}
