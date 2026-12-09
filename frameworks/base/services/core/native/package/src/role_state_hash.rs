// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package-owned encoding for `RoleServicePlatformHelper.computePackageStateHash()`.
//!
//! This deliberately retains Android 14's observable implementation quirks: Package states and
//! component sets use compact-collection order, the disabled-component count is not written, and
//! the final 8192-byte `BufferedOutputStream` tail is not flushed before reading the digest.

use super::settings::CertificateBytes;
use super::abx::write_modified_utf8;
use openssl::sha::Sha256;
use std::io::{self, Write};

const JAVA_BUFFER_SIZE: usize = 8192;

/// Incremental encoder for one coherent Package snapshot consumed by RoleService.
pub struct RolePackageStateHasher {
    output: JavaBufferedDigest,
}

impl RolePackageStateHasher {
    /// Starts an empty SHA-256 state behind Android's default-size buffered output stream.
    pub fn new() -> Self {
        Self {
            output: JavaBufferedDigest::new(),
        }
    }

    /// Appends one installed package in AOSP `ArrayMap.valueAt()` order.
    #[allow(clippy::too_many_arguments)]
    pub fn write_package(
        &mut self,
        package_name: &str,
        version_code: i64,
        enabled_state: i32,
        requested_permissions: &[String],
        enabled_components: &[String],
        disabled_components: &[String],
        current_signers: &[CertificateBytes],
    ) -> io::Result<()> {
        write_modified_utf8(&mut self.output, package_name)?;
        write_i64(&mut self.output, version_code);
        write_i32(&mut self.output, enabled_state);

        write_i32(
            &mut self.output,
            checked_i32_len(requested_permissions, "requested permissions")?,
        );
        for permission in requested_permissions {
            write_modified_utf8(&mut self.output, permission)?;
        }

        write_i32(
            &mut self.output,
            checked_i32_len(enabled_components, "enabled components")?,
        );
        for component in enabled_components {
            write_modified_utf8(&mut self.output, component)?;
        }

        // Android 14 computes this size but never writes it. Preserve that omission.
        let _disabled_components_size =
            checked_i32_len(disabled_components, "disabled components")?;
        for component in disabled_components {
            write_modified_utf8(&mut self.output, component)?;
        }

        for signer in current_signers {
            // `DataOutputStream.write(byte[])` is one bulk call.
            self.output.write_bytes(signer);
        }
        Ok(())
    }

    /// Reads the underlying digest without flushing or closing either Java-equivalent wrapper.
    pub fn finish(self) -> String {
        uppercase_hex(&self.output.finish_without_flush())
    }
}

impl Default for RolePackageStateHasher {
    fn default() -> Self {
        Self::new()
    }
}

/// Exact digest destination formed by
/// `DataOutputStream(BufferedOutputStream(MessageDigestOutputStream()))`.
struct JavaBufferedDigest {
    digest: Sha256,
    buffer: [u8; JAVA_BUFFER_SIZE],
    count: usize,
}

impl JavaBufferedDigest {
    fn new() -> Self {
        Self {
            digest: Sha256::new(),
            buffer: [0; JAVA_BUFFER_SIZE],
            count: 0,
        }
    }

    fn write_byte(&mut self, value: u8) {
        if self.count >= self.buffer.len() {
            self.flush_buffer();
        }
        self.buffer[self.count] = value;
        self.count += 1;
    }

    fn write_bytes(&mut self, bytes: &[u8]) {
        if bytes.len() >= self.buffer.len() {
            self.flush_buffer();
            self.digest.update(bytes);
            return;
        }
        if bytes.len() > self.buffer.len() - self.count {
            self.flush_buffer();
        }
        self.buffer[self.count..self.count + bytes.len()].copy_from_slice(bytes);
        self.count += bytes.len();
    }

    fn flush_buffer(&mut self) {
        if self.count != 0 {
            self.digest.update(&self.buffer[..self.count]);
            self.count = 0;
        }
    }

    fn finish_without_flush(self) -> [u8; 32] {
        self.digest.finish()
    }
}

impl Write for JavaBufferedDigest {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.write_bytes(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flush_buffer();
        Ok(())
    }
}

fn write_i32(output: &mut JavaBufferedDigest, value: i32) {
    // Android's DataOutputStream.writeInt makes four one-byte calls.
    for byte in value.to_be_bytes() {
        output.write_byte(byte);
    }
}

fn write_i64(output: &mut JavaBufferedDigest, value: i64) {
    // Android's DataOutputStream.writeLong makes one eight-byte bulk call.
    output.write_bytes(&value.to_be_bytes());
}

fn checked_i32_len<T>(values: &[T], field: &str) -> io::Result<i32> {
    i32::try_from(values.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{field} contains more than i32::MAX values"),
        )
    })
}

fn uppercase_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        encoded.push(char::from(HEX[usize::from(byte >> 4)]));
        encoded.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;
    use openssl::sha::sha256;

    #[test]
    fn preserves_androids_unflushed_final_buffer() {
        let mut hasher = RolePackageStateHasher::new();
        hasher
            .write_package("com.example.small", 7, 0, &[], &[], &[], &[])
            .unwrap();
        assert_eq!(hasher.finish(), uppercase_hex(&sha256(&[])));
    }

    #[test]
    fn writes_java_data_output_bytes_and_omits_disabled_component_count() {
        let permissions = vec!["android.permission.CAMERA".to_owned()];
        let enabled = vec!["com.example.Aa".to_owned(), "com.example.BB".to_owned()];
        let disabled = vec!["com.example.Disabled".to_owned()];
        let signers = vec![CertificateBytes::new(vec![0xa5; JAVA_BUFFER_SIZE])];
        let mut hasher = RolePackageStateHasher::new();
        hasher
            .write_package(
                "pkg\0😀",
                -2,
                3,
                &permissions,
                &enabled,
                &disabled,
                &signers,
            )
            .unwrap();

        let mut expected = Vec::new();
        write_modified_utf8(&mut expected, "pkg\0😀").unwrap();
        expected.extend_from_slice(&(-2_i64).to_be_bytes());
        expected.extend_from_slice(&3_i32.to_be_bytes());
        expected.extend_from_slice(&1_i32.to_be_bytes());
        write_modified_utf8(&mut expected, &permissions[0]).unwrap();
        expected.extend_from_slice(&2_i32.to_be_bytes());
        write_modified_utf8(&mut expected, &enabled[0]).unwrap();
        write_modified_utf8(&mut expected, &enabled[1]).unwrap();
        // There is intentionally no disabled-components count here.
        write_modified_utf8(&mut expected, &disabled[0]).unwrap();
        expected.extend_from_slice(&signers[0]);
        assert_eq!(hasher.finish(), uppercase_hex(&sha256(&expected)));
    }

    #[test]
    fn write_int_flushes_at_java_single_byte_boundary() {
        let mut output = JavaBufferedDigest::new();
        output.write_bytes(&vec![0x11; JAVA_BUFFER_SIZE - 2]);
        write_i32(&mut output, 0x2233_4455);
        let mut expected = vec![0x11; JAVA_BUFFER_SIZE - 2];
        expected.extend_from_slice(&[0x22, 0x33]);
        assert_eq!(output.finish_without_flush(), sha256(&expected));
    }
}
