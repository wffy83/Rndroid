// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original StringBlock instance cache. The pool remains androidfw's original
//! ResStringPool; rich-text construction stays in this original class owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_apk_assets::{native_pool, styles, StringBlockResources};
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{PlainText, TextLease, TextRef};
use crate::native_sparse_array::SparseArray;
use parking_lot::ReentrantMutex;
use std::{cell::RefCell, ffi::c_void, sync::{Arc, Mutex}};

enum Cache {
    Uninitialized,
    Dense(Vec<Option<TextRef>>),
    Sparse(SparseArray<TextRef>),
}
struct Fields {
    open: bool,
    cache: Cache,
    styles: Option<Arc<Mutex<StyleIds>>>,
}

/// The original eleven recognized StringBlock style IDs, initially -1. This
/// allocation is shared across reentrant getSequence/applyStyles, not copied
/// before callbacks which can discover more IDs.
pub(in crate::native_apk_assets) struct StyleIds([i32; 11]);
impl Default for StyleIds {
    fn default() -> Self { Self([-1; 11]) }
}
impl StyleIds {
    pub(in crate::native_apk_assets) fn position(&self, id: i32) -> Option<usize> {
        self.0.iter().position(|value| *value == id)
    }
    fn register(&mut self, id: i32, tag: &[u16]) {
        const TAGS: [&str; 11] = ["b", "i", "u", "tt", "big", "small", "sub",
            "sup", "strike", "li", "marquee"];
        for (index, known) in TAGS.iter().enumerate() {
            if tag.iter().copied().eq(known.encode_utf16()) {
                self.0[index] = id;
                return;
            }
        }
    }
}

/// One actual original StringBlock, owned by its ApkAssets or XmlBlock.
/// Cache state is never keyed by a native pool address in a process registry.
/// Holding table:
/// - pool / owned when owns_native, otherwise a synchronous original-owner loan /
///   original ResStringPool and its data / owned close, or ApkAssets/XmlBlock's
///   last valid native owner; XmlBlock Cursor retains its separate real block.
/// - fields.cache / independent immutable text/span members / same cached returns /
///   last StringBlock reference; returned TextLeases retain their own text.
/// - fields.styles / independent same-owner Arc / reentrant discovered style IDs /
///   last StringBlock or in-flight applyStyles call; no resource-owner back edge.
pub struct StringBlock {
    pool: *mut c_void,
    use_sparse: bool,
    owns_native: bool,
    fields: ReentrantMutex<RefCell<Fields>>,
}
// The original synchronized(this) covers pool reads, cache writes and close.
// Borrowed pools are private to their original ApkAssets/XmlBlock owner and
// retain the original caller's native-lifetime contract, not a fabricated lease.
unsafe impl Send for StringBlock {}
unsafe impl Sync for StringBlock {}

impl StringBlock {
    /// Original constructor borrowing its actual owner's pool token. It neither
    /// clones the StringBlock nor creates another cache for the same ApkAssets.
    ///
    /// # Safety
    /// The original owner keeps the ResStringPool alive through every call.
    pub unsafe fn from_pool(pool: *mut c_void, use_sparse: bool) -> Self {
        Self { pool, use_sparse, owns_native: false, fields: ReentrantMutex::new(
            RefCell::new(Fields { open: true, cache: Cache::Uninitialized, styles: None })) }
    }

    /// Original byte-array constructor. Its native bounds guard precedes
    /// ResStringPool construction; a malformed pool is IllegalArgumentException.
    /// # Safety
    /// If the original wrapping JNI range expression overflows, the caller
    /// must still supply a physically valid loan; Android adds no extra throw.
    pub unsafe fn from_bytes(bytes: Option<&[u8]>, offset: i32, length: i32,
        use_sparse: bool) -> Result<Self, CallbackFailure> {
        let bytes = bytes.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let size = bytes.len() as i32;
        if offset < 0 || offset >= size || length < 0 || length > size
            || offset.wrapping_add(length) > size {
            return Err(native_throwable_sdk::index_out_of_bounds_failure());
        }
        // NativeCreate's physical loan is only valid for its original valid
        // byte-array range. Overflow is not converted into a new Java guard.
        let pool = unsafe { native_pool::create(bytes.as_ptr().wrapping_offset(offset as isize),
            length as usize) };
        if pool.is_null() {
            return Err(native_throwable_sdk::illegal_argument_message(None));
        }
        let mut block = unsafe { Self::from_pool(pool, use_sparse) };
        block.owns_native = true;
        Ok(block)
    }

    /// Original nullable getSequence. An incremental string read returns null
    /// without populating the cache. Every nonnull public return is rooted.
    /// # Safety
    /// The original borrowed or owned native pool remains live through every
    /// uncached native read, including reentrant resource callbacks. Android
    /// does not add a post-close check here; cached reads do not need the pool.
    pub unsafe fn get_sequence(&self, index: i32, resources: &dyn StringBlockResources)
        -> Result<Option<TextLease>, CallbackFailure> {
        let monitor = self.fields.lock();
        let cached = {
            let fields = monitor.borrow();
            match &fields.cache {
                Cache::Dense(strings) => {
                    let slot = strings.get(index as usize).ok_or_else(|| {
                        let text = format!("length={}; index={index}", strings.len());
                        native_throwable_sdk::array_index_out_of_bounds_message(Some(
                            &text.to_utf16_vec()))
                    })?;
                    slot.clone()
                }
                Cache::Sparse(strings) => {
                    strings.get(index)
                }
                Cache::Uninitialized => None,
            }
        };
        // Cache entries are pool Strings or immutable resource-only style spans.
        // The text factory still verifies every buffer has no PCO captures.
        if let Some(cached) = cached { return Ok(Some(cached.rooted())); }
        if matches!(monitor.borrow().cache, Cache::Uninitialized) {
            let count = unsafe { native_pool::size(self.pool) }?;
            let cache = if self.use_sparse && count > 250 {
                Cache::Sparse(SparseArray::new())
            } else {
                let mut strings = Vec::new();
                strings.try_reserve_exact(count as usize)
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                strings.resize_with(count as usize, || None);
                Cache::Dense(strings)
            };
            monitor.borrow_mut().cache = cache;
        }
        let Some(string) = (unsafe { native_pool::string(self.pool, index) })? else {
            return Ok(None);
        };
        let string = PlainText::from_owned(string);
        let style = unsafe { native_pool::style(self.pool, index) }?;
        let result = if let Some(style) = style {
            let ids = monitor.borrow_mut().styles.get_or_insert_with(
                || Arc::new(Mutex::new(StyleIds::default()))).clone();
            for run in style.chunks_exact(3) {
                let id = run[0];
                if ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .position(id).is_some() { continue; }
                let Some(tag) = (unsafe { native_pool::string(self.pool, id) })? else {
                    return Ok(None);
                };
                ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).register(id, &tag);
            }
            styles::apply(self, string, &style, &ids, resources)?
        } else { Some(string) };
        if let Some(result) = &result {
            // Original cache assignment precedes outward return. No RefCell
            // borrow spans native reads, applyStyles or root acquisition.
            let retired = match &mut monitor.borrow_mut().cache {
                Cache::Dense(strings) => {
                    let length = strings.len();
                    let slot = strings.get_mut(index as usize).ok_or_else(|| {
                        let text = format!("length={length}; index={index}");
                        native_throwable_sdk::array_index_out_of_bounds_message(Some(
                            &text.to_utf16_vec()))
                    })?;
                    slot.replace(result.clone())
                }
                Cache::Sparse(strings) => strings.put(index, result.clone())?,
                Cache::Uninitialized => unreachable!("cache initialized before original pool read"),
            };
            drop(retired);
        }
        Ok(result.map(|value| value.rooted()))
    }

    pub(in crate::native_apk_assets) fn tag(&self, index: i32) -> Result<Option<Vec<u16>>, CallbackFailure> {
        unsafe { native_pool::string(self.pool, index) }
    }

    /// Original close is idempotent and does not erase cached values or add an
    /// mOpen check to getSequence. Borrowed pools are destroyed only by owner.
    pub fn close(&self) {
        let monitor = self.fields.lock();
        if !monitor.borrow().open { return; }
        monitor.borrow_mut().open = false;
        if self.owns_native { unsafe { native_pool::destroy(self.pool) }; }
    }
}
impl Drop for StringBlock {
    fn drop(&mut self) { self.close(); }
}
