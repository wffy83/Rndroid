// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
/// Original ComposeShader strong child fields and last-created child peers.
pub struct ComposeShader { a: Arc<Shader>, b: Arc<Shader>, mode: i32, peers: Mutex<(usize, usize)> }
impl ComposeShader {
    /// Same original nonnull check; no eager child shader creation.
    pub fn create(a: Option<Arc<Shader>>, b: Option<Arc<Shader>>, mode: i32)
        -> Result<Arc<Shader>, CallbackFailure> {
        let (Some(a), Some(b)) = (a,b) else { return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Shader parameters must not be null".to_utf16_vec()))); };
        Ok(Shader::from_factory(Arc::new(Self { a,b,mode,peers:Mutex::new((0,0)) })))
    }
}
impl ShaderFactory for ComposeShader {
    fn should_discard(&self, filter: bool) -> Result<bool, CallbackFailure> {
        let (old_a, old_b) = *self.peers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // Original || short-circuits B if A changed.
        Ok(self.a.native_instance(filter)?.as_ptr() as usize != old_a
            || self.b.native_instance(filter)?.as_ptr() as usize != old_b)
    }
    unsafe fn create(&self, matrix: usize, filter: bool, bitmaps: &mut ShaderBitmaps) -> Result<*mut c_void, CallbackFailure> {
        let a = self.a.native_instance(filter)?;
        self.peers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).0 = a.as_ptr() as usize;
        let b = self.b.native_instance(filter)?;
        self.peers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).1 = b.as_ptr() as usize;
        // Original nativeCreate invokes both default (false) getters AGAIN.
        let a = self.a.native_instance(false)?;
        let b = self.b.native_instance(false)?;
        #[cfg(native_framework_libcore)]
        {
            bitmaps.extend_from_slice(a.bitmaps());
            bitmaps.extend_from_slice(b.bitmaps());
        }
        #[cfg(not(native_framework_libcore))]
        let _ = bitmaps;
        Ok(native_hwui_shader_compose(matrix, a.as_ptr(), b.as_ptr(), self.mode))
    }
    fn check_software(&self, check: &mut dyn FnMut() -> Result<bool, CallbackFailure>)
        -> Result<(), CallbackFailure> { self.a.check_software(check)?; self.b.check_software(check) }
}
extern "C" {
    // ABI-INTEROP: ComposeShader_create
    fn native_hwui_shader_compose(matrix: usize, a: *mut c_void, b: *mut c_void, mode: i32) -> *mut c_void;
}
