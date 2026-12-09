/*
 * Copyright (C) 2021 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */
// Modified for the Native Android port.

//! Utilities for Signature Verification

use anyhow::{anyhow, ensure, Context, Error, Result};
use byteorder::{LittleEndian, ReadBytesExt};
use bytes::{Buf, BufMut, Bytes, BytesMut};
use openssl::hash::{DigestBytes, Hasher, MessageDigest};
use std::cmp::min;
use std::io::{self, Cursor, ErrorKind, Read, Seek, SeekFrom, Take};

use crate::algorithms::{ContentDigestAlgorithm, SignatureAlgorithmID};
use crate::hashtree::HashTree;
use crate::ziputil::{set_central_directory_offset, zip_sections};

const APK_SIG_BLOCK_MIN_SIZE: u32 = 32;
const APK_SIG_BLOCK_MAGIC: u128 = 0x3234206b636f6c4220676953204b5041;

const CHUNK_SIZE_BYTES: u64 = 1024 * 1024;
const CHUNK_HEADER_TOP: &[u8] = &[0x5a];
const CHUNK_HEADER_MID: &[u8] = &[0xa5];
const APK_VERITY_BLOCK_SIZE: u64 = 4096;
const APK_VERITY_SALT: [u8; 8] = [0; 8];
const EOCD_CENTRAL_DIRECTORY_OFFSET_FIELD_OFFSET: u64 = 16;
const EOCD_CENTRAL_DIRECTORY_OFFSET_FIELD_SIZE: u64 = 4;

/// The [APK structure] has four major sections:
///
/// | Zip contents | APK Signing Block | Central directory | EOCD(End of Central Directory) |
///
/// This structure contains the offset/size information of all the sections except the Zip contents.
///
/// [APK structure]: https://source.android.com/docs/security/apksigning/v2#apk-signing-block
pub struct ApkSections<R> {
    inner: R,
    signing_block_offset: u32,
    signing_block_size: u32,
    central_directory_offset: u32,
    central_directory_size: u32,
    eocd_offset: u32,
    eocd_size: u32,
}

impl<R: Read + Seek> ApkSections<R> {
    pub fn new(reader: R) -> Result<ApkSections<R>> {
        let (mut reader, zip_sections) = zip_sections(reader)?;
        let (signing_block_offset, signing_block_size) =
            find_signing_block(&mut reader, zip_sections.central_directory_offset)?;
        Ok(ApkSections {
            inner: reader,
            signing_block_offset,
            signing_block_size,
            central_directory_offset: zip_sections.central_directory_offset,
            central_directory_size: zip_sections.central_directory_size,
            eocd_offset: zip_sections.eocd_offset,
            eocd_size: zip_sections.eocd_size,
        })
    }

    /// Returns the APK Signature Scheme block contained in the provided file for the given ID
    /// and the additional information relevant for verifying the block against the file.
    pub fn find_signature(&mut self, block_id: u32) -> Result<Bytes> {
        let signing_block = self.bytes(self.signing_block_offset, self.signing_block_size)?;
        find_signature_scheme_block(Bytes::from(signing_block), block_id)
    }

    /// Computes digest with "signature algorithm" over APK contents, central directory, and EOCD.
    /// 1. The digest of each chunk is computed over the concatenation of byte 0xa5, the chunk’s
    ///    length in bytes (little-endian uint32), and the chunk’s contents.
    /// 2. The top-level digest is computed over the concatenation of byte 0x5a, the number of
    ///    chunks (little-endian uint32), and the concatenation of digests of the chunks in the
    ///    order the chunks appear in the APK.
    /// (see https://source.android.com/security/apksigning/v2#integrity-protected-contents)
    pub(crate) fn compute_digest(
        &mut self,
        signature_algorithm_id: SignatureAlgorithmID,
    ) -> Result<Vec<u8>> {
        self.compute_content_digest(signature_algorithm_id.content_digest_algorithm())
    }

    pub(crate) fn compute_content_digest(
        &mut self,
        content_digest_algorithm: ContentDigestAlgorithm,
    ) -> Result<Vec<u8>> {
        if content_digest_algorithm == ContentDigestAlgorithm::VerityChunkedSha256 {
            return self.compute_apk_verity_digest();
        }

        let message_digest = match content_digest_algorithm {
            ContentDigestAlgorithm::ChunkedSha256 => MessageDigest::sha256(),
            ContentDigestAlgorithm::ChunkedSha512 => MessageDigest::sha512(),
            ContentDigestAlgorithm::VerityChunkedSha256 => unreachable!(),
        };
        let digester = Digester { message_digest };
        let mut digests_of_chunks = BytesMut::new();
        let mut chunk_count = 0u32;
        let mut chunk = vec![0u8; CHUNK_SIZE_BYTES as usize];
        for data in &[
            ApkSections::zip_entries,
            ApkSections::central_directory,
            ApkSections::eocd_for_verification,
        ] {
            let mut data = data(self)?;
            while data.limit() > 0 {
                let chunk_size = min(CHUNK_SIZE_BYTES, data.limit());
                let slice = &mut chunk[..(chunk_size as usize)];
                data.read_exact(slice)?;
                digests_of_chunks.put_slice(
                    digester.digest(slice, CHUNK_HEADER_MID, chunk_size as u32)?.as_ref(),
                );
                chunk_count += 1;
            }
        }
        Ok(digester.digest(&digests_of_chunks, CHUNK_HEADER_TOP, chunk_count)?.as_ref().into())
    }

    /// Android checks the source length appended to a signed verity root even when it skips
    /// full APK integrity verification while collecting system-partition certificates.
    pub(crate) fn verify_verity_source_length(&mut self, digest: &[u8]) -> Result<()> {
        ensure!(digest.len() == 40, "Verity digest size is wrong: {}", digest.len());
        let file_size = self.inner.seek(SeekFrom::End(0))?;
        let source_length = file_size
            .checked_sub(self.signing_block_size as u64)
            .context("APK Signing Block exceeds file size")?;
        ensure!(
            u64::from_le_bytes(digest[32..40].try_into().unwrap()) == source_length,
            "APK content size did not verify"
        );
        Ok(())
    }

    fn compute_apk_verity_digest(&mut self) -> Result<Vec<u8>> {
        ensure!(
            self.signing_block_offset as u64 % APK_VERITY_BLOCK_SIZE == 0,
            "APK Signing Block does not start at a page boundary: {}",
            self.signing_block_offset
        );
        ensure!(
            self.signing_block_size as u64 % APK_VERITY_BLOCK_SIZE == 0,
            "APK Signing Block size is not a multiple of 4096: {}",
            self.signing_block_size
        );

        let file_size = self.inner.seek(SeekFrom::End(0))?;
        let expected_file_size = (self.eocd_offset as u64)
            .checked_add(self.eocd_size as u64)
            .context("APK file size overflow")?;
        ensure!(
            file_size == expected_file_size,
            "ZIP EOCD does not end at APK file end: {} vs {}",
            expected_file_size,
            file_size
        );
        let source_size = file_size
            .checked_sub(self.signing_block_size as u64)
            .context("APK Signing Block exceeds file size")?;
        let input_size = usize::try_from(source_size).context("APK is too large for APK-verity")?;
        let mut input = ApkVerityReader::new(
            &mut self.inner,
            self.signing_block_offset,
            self.central_directory_offset,
            self.eocd_offset,
            file_size,
        )?;
        ensure!(
            input.logical_end == source_size,
            "APK-verity logical length mismatch: {} vs {}",
            input.logical_end,
            source_size
        );
        let hash_tree = HashTree::from_apk_verity(
            &mut input,
            input_size,
            &APK_VERITY_SALT,
            APK_VERITY_BLOCK_SIZE as usize,
            MessageDigest::sha256(),
        )?;
        ensure!(
            input.logical_position == source_size,
            "APK-verity input length mismatch: consumed {} vs expected {}",
            input.logical_position,
            source_size
        );

        let mut digest = hash_tree.root_hash;
        digest.extend_from_slice(&source_size.to_le_bytes());
        Ok(digest)
    }

    fn zip_entries(&mut self) -> Result<Take<Box<dyn Read + '_>>> {
        scoped_read(&mut self.inner, 0, self.signing_block_offset as u64)
    }

    fn central_directory(&mut self) -> Result<Take<Box<dyn Read + '_>>> {
        scoped_read(
            &mut self.inner,
            self.central_directory_offset as u64,
            self.central_directory_size as u64,
        )
    }

    fn eocd_for_verification(&mut self) -> Result<Take<Box<dyn Read + '_>>> {
        let mut eocd = self.bytes(self.eocd_offset, self.eocd_size)?;
        // Protection of section 4 (ZIP End of Central Directory) is complicated by the section
        // containing the offset of ZIP Central Directory. The offset changes when the size of the
        // APK Signing Block changes, for instance, when a new signature is added. Thus, when
        // computing digest over the ZIP End of Central Directory, the field containing the offset
        // of ZIP Central Directory must be treated as containing the offset of the APK Signing
        // Block.
        set_central_directory_offset(&mut eocd, self.signing_block_offset)?;
        Ok(Read::take(Box::new(Cursor::new(eocd)), self.eocd_size as u64))
    }

    fn bytes(&mut self, offset: u32, size: u32) -> Result<Vec<u8>> {
        self.inner.seek(SeekFrom::Start(offset as u64))?;
        let mut buf = vec![0u8; size as usize];
        self.inner.read_exact(&mut buf)?;
        Ok(buf)
    }
}

/// A streaming view of the APK bytes protected by APK-verity. It elides the APK Signing Block and
/// substitutes the Signing Block offset for the mutable Central Directory offset in the EOCD.
struct ApkVerityReader<'a, R> {
    source: &'a mut R,
    logical_position: u64,
    first_end: u64,
    second_end: u64,
    patch_end: u64,
    logical_end: u64,
    central_directory_offset: u64,
    after_eocd_offset_field: u64,
    patch: [u8; EOCD_CENTRAL_DIRECTORY_OFFSET_FIELD_SIZE as usize],
    source_position: Option<u64>,
}

impl<'a, R: Read + Seek> ApkVerityReader<'a, R> {
    fn new(
        source: &'a mut R,
        signing_block_offset: u32,
        central_directory_offset: u32,
        eocd_offset: u32,
        file_size: u64,
    ) -> Result<Self> {
        let signing_block_offset = signing_block_offset as u64;
        let central_directory_offset = central_directory_offset as u64;
        let eocd_offset = eocd_offset as u64;
        let eocd_offset_field = eocd_offset
            .checked_add(EOCD_CENTRAL_DIRECTORY_OFFSET_FIELD_OFFSET)
            .context("EOCD Central Directory offset position overflow")?;
        let after_eocd_offset_field = eocd_offset_field
            .checked_add(EOCD_CENTRAL_DIRECTORY_OFFSET_FIELD_SIZE)
            .context("EOCD Central Directory offset end overflow")?;
        ensure!(
            signing_block_offset <= central_directory_offset,
            "APK Signing Block overlaps Central Directory"
        );
        ensure!(
            central_directory_offset <= eocd_offset_field,
            "Central Directory starts after its EOCD offset field"
        );
        ensure!(
            after_eocd_offset_field <= file_size,
            "EOCD Central Directory offset field exceeds APK file"
        );

        let second_size = eocd_offset_field - central_directory_offset;
        let second_end = signing_block_offset
            .checked_add(second_size)
            .context("APK-verity logical offset overflow")?;
        let patch_end = second_end
            .checked_add(EOCD_CENTRAL_DIRECTORY_OFFSET_FIELD_SIZE)
            .context("APK-verity logical offset overflow")?;
        let logical_end = patch_end
            .checked_add(file_size - after_eocd_offset_field)
            .context("APK-verity logical length overflow")?;
        let patch = u32::try_from(signing_block_offset)
            .context("APK Signing Block offset exceeds 32-bit ZIP field")?
            .to_le_bytes();

        Ok(Self {
            source,
            logical_position: 0,
            first_end: signing_block_offset,
            second_end,
            patch_end,
            logical_end,
            central_directory_offset,
            after_eocd_offset_field,
            patch,
            source_position: None,
        })
    }

    fn read_source(&mut self, output: &mut [u8], physical_offset: u64) -> io::Result<usize> {
        if self.source_position != Some(physical_offset) {
            self.source.seek(SeekFrom::Start(physical_offset))?;
        }
        let read = self.source.read(output)?;
        self.source_position = Some(physical_offset + read as u64);
        Ok(read)
    }
}

impl<R: Read + Seek> Read for ApkVerityReader<'_, R> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() || self.logical_position == self.logical_end {
            return Ok(0);
        }

        let mut written = 0;
        while written < output.len() && self.logical_position < self.logical_end {
            let (physical_offset, segment_end) = if self.logical_position < self.first_end {
                (Some(self.logical_position), self.first_end)
            } else if self.logical_position < self.second_end {
                (
                    Some(self.central_directory_offset + (self.logical_position - self.first_end)),
                    self.second_end,
                )
            } else if self.logical_position < self.patch_end {
                let patch_offset = (self.logical_position - self.second_end) as usize;
                let count =
                    min(output.len() - written, self.patch.len().saturating_sub(patch_offset));
                output[written..written + count]
                    .copy_from_slice(&self.patch[patch_offset..patch_offset + count]);
                written += count;
                self.logical_position += count as u64;
                continue;
            } else {
                (
                    Some(self.after_eocd_offset_field + (self.logical_position - self.patch_end)),
                    self.logical_end,
                )
            };

            let count = min(
                output.len() - written,
                usize::try_from(segment_end - self.logical_position).unwrap_or(usize::MAX),
            );
            let read = self.read_source(
                &mut output[written..written + count],
                physical_offset.expect("file-backed APK-verity segment"),
            )?;
            written += read;
            self.logical_position += read as u64;
            if read < count {
                break;
            }
        }
        Ok(written)
    }
}

fn scoped_read<'a, R: Read + Seek>(
    src: &'a mut R,
    offset: u64,
    size: u64,
) -> Result<Take<Box<dyn Read + 'a>>> {
    src.seek(SeekFrom::Start(offset))?;
    Ok(Read::take(Box::new(src), size))
}

struct Digester {
    message_digest: MessageDigest,
}

impl Digester {
    // v2/v3 digests are computed after prepending "header" byte and "size" info.
    fn digest(&self, data: &[u8], header: &[u8], size: u32) -> Result<DigestBytes> {
        let mut hasher = Hasher::new(self.message_digest)?;
        hasher.update(header)?;
        hasher.update(&size.to_le_bytes())?;
        hasher.update(data)?;
        Ok(hasher.finish()?)
    }
}

fn find_signing_block<T: Read + Seek>(
    reader: &mut T,
    central_directory_offset: u32,
) -> Result<(u32, u32)> {
    // FORMAT:
    // OFFSET       DATA TYPE  DESCRIPTION
    // * @+0  bytes uint64:    size in bytes (excluding this field)
    // * @+8  bytes payload
    // * @-24 bytes uint64:    size in bytes (same as the one above)
    // * @-16 bytes uint128:   magic
    if central_directory_offset < APK_SIG_BLOCK_MIN_SIZE {
        return Err(Error::new(io::Error::new(
            ErrorKind::NotFound,
            format!(
                "APK too small for APK Signing Block. ZIP Central Directory offset: {}",
                central_directory_offset
            ),
        )));
    }
    reader.seek(SeekFrom::Start((central_directory_offset - 24) as u64))?;
    let size_in_footer = reader.read_u64::<LittleEndian>()?;
    if reader.read_u128::<LittleEndian>()? != APK_SIG_BLOCK_MAGIC {
        return Err(Error::new(io::Error::new(
            ErrorKind::NotFound,
            "No APK Signing Block before ZIP Central Directory",
        )));
    }
    ensure!(
        size_in_footer >= 24 && size_in_footer <= u32::MAX as u64 - 8,
        "APK Signing Block size out of range: {}",
        size_in_footer
    );
    let total_size = size_in_footer as u32 + 8;
    let signing_block_offset = central_directory_offset
        .checked_sub(total_size)
        .ok_or_else(|| anyhow!("APK Signing Block size out of range: {}", size_in_footer))?;
    reader.seek(SeekFrom::Start(signing_block_offset as u64))?;
    let size_in_header = reader.read_u64::<LittleEndian>()?;
    // This corresponds to APK Signature Scheme v3 verification step 1a.
    ensure!(
        size_in_header == size_in_footer,
        "APK Signing Block sizes in header and footer do not match: {} vs {}",
        size_in_header,
        size_in_footer
    );
    Ok((signing_block_offset, total_size))
}

fn find_signature_scheme_block(buf: Bytes, block_id: u32) -> Result<Bytes> {
    // FORMAT:
    // OFFSET       DATA TYPE  DESCRIPTION
    // * @+0  bytes uint64:    size in bytes (excluding this field)
    // * @+8  bytes pairs
    // * @-24 bytes uint64:    size in bytes (same as the one above)
    // * @-16 bytes uint128:   magic
    ensure!(buf.len() >= APK_SIG_BLOCK_MIN_SIZE as usize, "APK Signing Block is too short");
    let mut pairs = buf.slice(8..(buf.len() - 24));
    let mut entry_count = 0;
    while pairs.has_remaining() {
        entry_count += 1;
        ensure!(
            pairs.remaining() >= 8,
            "Insufficient data to read size of APK Signing Block entry #{}",
            entry_count
        );
        let length = pairs.get_u64_le();
        ensure!(
            (4..=usize::MAX as u64).contains(&length),
            "APK Signing Block entry #{} size out of range: {}",
            entry_count,
            length
        );
        ensure!(
            length as usize <= pairs.remaining(),
            "APK Signing Block entry #{} size out of range: {}, available: {}",
            entry_count,
            length,
            pairs.remaining()
        );
        let mut pair = pairs.split_to(length as usize);
        let id = pair.get_u32_le();
        if id == block_id {
            return Ok(pair);
        }
    }
    let context =
        format!("No APK Signature Scheme block in APK Signing Block with ID: {}", block_id);
    Err(Error::new(io::Error::from(ErrorKind::NotFound)).context(context))
}

#[cfg(test)]
mod tests {
    use super::*;
    use byteorder::LittleEndian;
    use std::fs::File;
    use std::mem::size_of_val;

    use crate::v3::APK_SIGNATURE_SCHEME_V3_BLOCK_ID;

    const CENTRAL_DIRECTORY_HEADER_SIGNATURE: u32 = 0x02014b50;

    #[test]
    fn test_apk_sections() {
        let apk_file = File::open("tests/data/v3-only-with-ecdsa-sha512-p521.apk").unwrap();
        let apk_sections = ApkSections::new(apk_file).unwrap();
        let mut reader = &apk_sections.inner;

        // Checks APK Signing Block.
        assert_eq!(
            apk_sections.signing_block_offset + apk_sections.signing_block_size,
            apk_sections.central_directory_offset
        );
        let apk_signature_offset = SeekFrom::Start(
            apk_sections.central_directory_offset as u64 - size_of_val(&APK_SIG_BLOCK_MAGIC) as u64,
        );
        reader.seek(apk_signature_offset).unwrap();
        assert_eq!(reader.read_u128::<LittleEndian>().unwrap(), APK_SIG_BLOCK_MAGIC);

        // Checks Central directory.
        assert_eq!(reader.read_u32::<LittleEndian>().unwrap(), CENTRAL_DIRECTORY_HEADER_SIGNATURE);
        assert_eq!(
            apk_sections.central_directory_offset + apk_sections.central_directory_size,
            apk_sections.eocd_offset
        );

        // Checks EOCD.
        assert_eq!(
            reader.metadata().unwrap().len(),
            (apk_sections.eocd_offset + apk_sections.eocd_size) as u64
        );
    }

    #[test]
    fn test_apk_digest() {
        let apk_file = File::open("tests/data/v3-only-with-dsa-sha256-1024.apk").unwrap();
        let mut apk_sections = ApkSections::new(apk_file).unwrap();
        let digest = apk_sections.compute_digest(SignatureAlgorithmID::DsaWithSha256).unwrap();
        assert_eq!(
            "0df2426ea33aedaf495d88e5be0c6a1663ff0a81c5ed12d5b2929ae4b4300f2f",
            hex::encode(&digest[..])
        );
    }

    #[test]
    fn test_apk_sections_cannot_find_signature() {
        let apk_file = File::open("tests/data/v2-only-two-signers.apk").unwrap();
        let mut apk_sections = ApkSections::new(apk_file).unwrap();
        let result = apk_sections.find_signature(APK_SIGNATURE_SCHEME_V3_BLOCK_ID);

        assert!(result.is_err());
        let error = result.unwrap_err();
        assert_eq!(error.downcast_ref::<io::Error>().unwrap().kind(), ErrorKind::NotFound);
        assert!(
            error.to_string().contains(&APK_SIGNATURE_SCHEME_V3_BLOCK_ID.to_string()),
            "Error should contain the block ID: {}",
            error
        );
    }

    #[test]
    fn test_apk_sections_find_signature() {
        let apk_file = File::open("tests/data/v3-only-with-dsa-sha256-1024.apk").unwrap();
        let mut apk_sections = ApkSections::new(apk_file).unwrap();
        let signature = apk_sections.find_signature(APK_SIGNATURE_SCHEME_V3_BLOCK_ID).unwrap();

        let expected_v3_signature_block_size = 1289; // Only for this specific APK
        assert_eq!(signature.len(), expected_v3_signature_block_size);
    }
}
