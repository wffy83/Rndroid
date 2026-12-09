// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ResourcesImpl's four-slot cyclical XML block cache, not a cache of parser cursors.
use super::*;

#[repr(C)]
pub(super) struct NativeXmlBlock {
    _private: [u8; 0],
}

extern "C" {
    fn native_xml_block_create(data: *const u8, length: usize) -> *mut NativeXmlBlock;
    fn native_compiled_xml_acquire_block(parser: *const NativeCompiledXml) -> *mut NativeXmlBlock;
    fn native_xml_block_new_parser(
        block: *const NativeXmlBlock,
        source_resource_id: u32,
        error: *mut c_char,
        capacity: usize,
    ) -> *mut NativeCompiledXml;
    fn native_xml_block_destroy(block: *mut NativeXmlBlock);
}

/// An owned XmlBlock reference. Each parser independently retains its immutable native tree.
/// Holding table: native block / independent native member / copied XML bytes, original
/// ResXMLTree and its borrowed StringBlock pool / last block, parser or Cursor release.
#[derive(Debug)]
pub struct ResourceXmlBlock(pub(super) NonNull<NativeXmlBlock>);

// The native tree is immutable after construction. Only separate ResXMLParser objects advance
// cursors; cache access and block-reference destruction are serialized by ResourcesImpl's lock.
unsafe impl Send for ResourceXmlBlock {}

impl ResourceXmlBlock {
    /// Original XmlBlock byte-array nativeCreate, without Java array pin/copy machinery.
    /// Range checks precede native construction; malformed data is IllegalArgumentException.
    pub fn from_bytes(bytes: Option<&[u8]>, offset: i32, length: i32)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        let bytes = bytes.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if offset < 0 || length < 0 || offset as usize >= bytes.len()
            || length as usize > bytes.len().saturating_sub(offset as usize) {
            return Err(native_throwable_sdk::index_out_of_bounds_failure());
        }
        // A Java array cannot exceed jint length. The subtraction also excludes
        // the old JNI signed-overflow/OOB case rather than creating an invalid loan.
        let block = unsafe { native_xml_block_create(bytes.as_ptr().add(offset as usize),
            length as usize) };
        NonNull::new(block).map(Self)
            .ok_or_else(|| native_throwable_sdk::illegal_argument_message(None))
    }

    /// Creates an independent original parse state, retaining this same immutable block.
    /// The source resource ID belongs to this new parser rather than to the block.
    pub fn new_parser(
        &self,
        source_resource_id: u32,
    ) -> Result<XmlParserHandle, PackageResourcesError> {
        let mut error = [0 as c_char; 512];
        // SAFETY: This block remains live; the bridge returns a uniquely owned parser holding
        // its own reference to the block, with a fresh cursor and this call's source ID.
        let parser = unsafe {
            native_xml_block_new_parser(
                self.0.as_ptr(),
                source_resource_id,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        NonNull::new(parser)
            .map(XmlParserHandle)
            .ok_or_else(|| package_bridge_error(&error))
    }
}

impl XmlParserHandle {
    /// The original Parser.mBlock member, independently held from mParseState.
    /// This keeps the pool live through close, TypedArray reads and callbacks.
    pub fn retain_block(&self) -> ResourceXmlBlock {
        // This parser owns a nonnull immutable block throughout the synchronous copy.
        ResourceXmlBlock(unsafe { NonNull::new_unchecked(
            native_compiled_xml_acquire_block(self.0.as_ptr())) })
    }
}

impl Drop for ResourceXmlBlock {
    fn drop(&mut self) {
        // SAFETY: Releasing this reference does not destroy a tree retained by live parsers.
        unsafe { native_xml_block_destroy(self.0.as_ptr()) };
    }
}

#[derive(Debug)]
struct CachedXmlBlock {
    cookie: i32,
    file: String,
    block: ResourceXmlBlock,
}

/// The cache owned by one ResourcesImpl. The owner must serialize load and flush together.
#[derive(Debug)]
pub struct XmlBlockCache {
    blocks: [Option<CachedXmlBlock>; 4],
    last_index: i32,
}

impl Default for XmlBlockCache {
    fn default() -> Self {
        Self {
            blocks: std::array::from_fn(|_| None),
            last_index: -1,
        }
    }
}

impl XmlBlockCache {
    /// Loads a fresh parser, opening an asset only on a cookie/file cache miss.
    /// Cookies use the bridge's native zero-based representation consistently for both inputs.
    pub fn load(
        &mut self,
        cookie: i32,
        file: &str,
        source_resource_id: u32,
        open: impl FnOnce() -> Result<ResourceXmlBlock, PackageResourcesError>,
    ) -> Result<XmlParserHandle, PackageResourcesError> {
        if source_resource_id == 0 {
            return Err(PackageResourcesError::InvalidFacts(
                "compiled XML source resource identifier is zero".to_owned(),
            ));
        }
        for cached in self.blocks.iter().flatten() {
            if cached.cookie == cookie && cached.file == file {
                // Hits do not advance the cyclical replacement index. Resource IDs are parser
                // state, not block identity: aliases to one file still get their own source ID.
                return cached.block.new_parser(source_resource_id);
            }
        }
        // A failed open preserves every previous entry and the replacement position.
        let block = open()?;
        self.last_index = (self.last_index + 1) % self.blocks.len() as i32;
        let slot = &mut self.blocks[self.last_index as usize];
        drop(slot.take());
        let cached = slot.insert(CachedXmlBlock {
            cookie,
            file: file.to_owned(),
            block,
        });
        // Insert before parser construction: parser failure does not undo a successful open.
        cached.block.new_parser(source_resource_id)
    }

    /// ResourcesImpl.flushLayoutCache: release all block references, retaining the last index.
    pub fn flush(&mut self) {
        for slot in &mut self.blocks {
            drop(slot.take());
        }
    }
}
