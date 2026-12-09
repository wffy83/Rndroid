// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original OpenSSLProvider SHA-1 service and OpenSSLMessageDigestJDK SPI state.
//! The engine is the same mature shared BoringSSL EVP implementation, not an APP digest.
use std::{cell::Cell, ffi::{c_char, c_void, CStr}, ptr::NonNull};

extern "C" {
    fn EVP_sha1() -> *const c_void;
    fn EVP_MD_size(md: *const c_void) -> i32;
    fn EVP_MD_CTX_create() -> *mut c_void;
    fn EVP_MD_CTX_destroy(ctx: *mut c_void);
    fn EVP_DigestInit_ex(ctx: *mut c_void, md: *const c_void, engine: *mut c_void) -> i32;
    fn EVP_DigestUpdate(ctx: *mut c_void, input: *const c_void, length: usize) -> i32;
    fn EVP_DigestFinal_ex(ctx: *mut c_void, output: *mut u8, written: *mut u32) -> i32;
    fn ERR_get_error() -> u32;
    fn ERR_error_string_n(error: u32, output: *mut c_char, length: usize);
    fn ERR_clear_error();
    fn RAND_bytes(output: *mut u8, length: usize) -> i32;
    fn native_monitor_create() -> *mut c_void;
    fn native_monitor_destroy(monitor: *mut c_void);
    fn native_monitor_enter(monitor: *mut c_void);
    fn native_monitor_exit(monitor: *mut c_void) -> i32;
}

/// Original OpenSSLProvider service/aliases selected before constructing the SPI.
pub fn has_sha1_service(algorithm: &[u16]) -> bool {
    ["SHA-1", "SHA1", "SHA", "1.3.14.3.2.26"].iter().any(|alias| {
        algorithm.len() == alias.len() && algorithm.iter().zip(alias.bytes())
            .all(|(unit, ascii)| *unit <= 127 && (*unit as u8).eq_ignore_ascii_case(&ascii))
    })
}

/// The original NativeCrypto exception selection, before Core constructs the Throwable.
pub enum EngineFailure {
    ContextAllocation,
    OutputAllocation,
    Crypto { class: Option<&'static str>, message: String },
}

/// Original OpenSSLRandom SPI. Its public constructor is empty: no RAND call, entropy
/// acquisition or seed operation happens until an actual engine method is requested.
/// This remains a Conscrypt allocation/type, not an APP random-number implementation.
#[derive(Default)]
pub struct OpenSslRandom { _private: () }
impl OpenSslRandom {
    /// Original OpenSSLRandom(), selected as OpenSSLProvider's SHA1PRNG service.
    pub fn new() -> Self { Self::default() }
    /// Original OpenSSLRandom.engineNextBytes→NativeCrypto.RAND_bytes, using
    /// the one shared mature BoringSSL RNG/data rather than an APP generator.
    pub fn engine_next_bytes(&self, output: &mut [u8]) -> Result<(), EngineFailure> {
        // This tree's RAND_bytes calls RAND_bytes_with_additional_data and
        // returns 1; entropy failure follows that mature owner's own fatal
        // path. Keep the original NativeCrypto error boundary if it returns.
        if unsafe { RAND_bytes(output.as_mut_ptr(), output.len()) } <= 0 {
            return Err(crypto_failure());
        }
        Ok(())
    }
}

fn crypto_failure() -> EngineFailure {
    struct Clear;
    impl Drop for Clear { fn drop(&mut self) { unsafe { ERR_clear_error(); } } }
    let _clear = Clear;
    let error = unsafe { ERR_get_error() };
    let message = if error == 0 { "Unknown BoringSSL error".to_owned() } else {
        let mut text = [0 as c_char; 256];
        unsafe { ERR_error_string_n(error, text.as_mut_ptr(), text.len()); }
        unsafe { CStr::from_ptr(text.as_ptr()) }.to_string_lossy().into_owned()
    };
    // Original jniutil::throwForEvpError selected by a real EVP error, never by
    // diagnostic text. SHA-1's actual allocation failure uses the original default
    // RuntimeException path; update/final are infallible in this paired BoringSSL.
    let class = if (error >> 24) & 255 == 6 {
        match error & 4095 {
            118 => Some("java.security.InvalidKeyException"),
            128 => Some("java.security.NoSuchAlgorithmException"),
            _ => None,
        }
    } else { None };
    EngineFailure::Crypto { class, message }
}

/// The actual synchronized SHA1 SPI; its monitor is distinct from MessageDigest Delegate.
pub struct Sha1 {
    monitor: NonNull<c_void>,
    ctx: NonNull<c_void>,
    evp_md: *const c_void,
    size: usize,
    initialized: Cell<bool>,
}
// All SPI operations use the original same-object monitor; EVP state never escapes.
unsafe impl Send for Sha1 {}
unsafe impl Sync for Sha1 {}

// One scoped acquisition of the SPI's own monitor from the existing ART provider.
struct MonitorGuard<'a>(&'a NonNull<c_void>);
impl Drop for MonitorGuard<'_> {
    fn drop(&mut self) {
        assert_eq!(unsafe { native_monitor_exit(self.0.as_ptr()) }, 0);
    }
}

impl Sha1 {
    /// Original SHA1 constructor after EvpMdRef's SHA1 algorithm/size selection.
    pub fn new() -> Result<Self, EngineFailure> {
        let evp_md = unsafe { EVP_sha1() };
        let size = unsafe { EVP_MD_size(evp_md) } as usize;
        let ctx = NonNull::new(unsafe { EVP_MD_CTX_create() })
            .ok_or(EngineFailure::ContextAllocation)?;
        let monitor = NonNull::new(unsafe { native_monitor_create() })
            .expect("native monitor allocation");
        Ok(Self { monitor, ctx, evp_md, size, initialized: Cell::new(false) })
    }

    fn lock(&self) -> MonitorGuard<'_> {
        unsafe { native_monitor_enter(self.monitor.as_ptr()); }
        MonitorGuard(&self.monitor)
    }
    fn ensure_initialized(&self) -> Result<(), EngineFailure> {
        if !self.initialized.get() {
            if unsafe { EVP_DigestInit_ex(self.ctx.as_ptr(), self.evp_md, std::ptr::null_mut()) } == 0 {
                return Err(crypto_failure());
            }
            self.initialized.set(true);
        }
        Ok(())
    }
    /// Original synchronized engineUpdate(byte[],0,length).
    pub fn update(&self, input: &[u8]) -> Result<(), EngineFailure> {
        let _guard = self.lock();
        self.ensure_initialized()?;
        if unsafe { EVP_DigestUpdate(self.ctx.as_ptr(), input.as_ptr().cast(), input.len()) } == 0 {
            return Err(crypto_failure());
        }
        Ok(())
    }
    /// Original engineDigest allocates before final and resets its initialized flag only on success.
    pub fn digest(&self) -> Result<Vec<u8>, EngineFailure> {
        let _guard = self.lock();
        self.ensure_initialized()?;
        let mut output = Vec::new();
        output.try_reserve_exact(self.size).map_err(|_| EngineFailure::OutputAllocation)?;
        output.resize(self.size, 0);
        let mut written = u32::MAX;
        if unsafe { EVP_DigestFinal_ex(self.ctx.as_ptr(), output.as_mut_ptr(), &mut written) } == 0 {
            return Err(crypto_failure());
        }
        self.initialized.set(false);
        Ok(output)
    }
}
impl Drop for Sha1 {
    fn drop(&mut self) {
        unsafe {
            EVP_MD_CTX_destroy(self.ctx.as_ptr());
            native_monitor_destroy(self.monitor.as_ptr());
        }
    }
}
