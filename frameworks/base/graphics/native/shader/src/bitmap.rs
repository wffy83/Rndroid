// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
struct Fields { filter_mode: i32, filter_from_paint: bool, direct: bool, request_direct: bool, max_aniso: i32 }
/// Original BitmapShader fields; Bitmap and its peer remain their original owner.
pub struct BitmapShader { bitmap: ShaderBitmapSource, tile_x: i32, tile_y: i32, fields: Mutex<Fields> }
impl BitmapShader {
    /// Original private constructor, including exact null/recycled checks.
    pub fn new(bitmap: Option<ShaderBitmapSource>, tile_x: i32, tile_y: i32)
        -> Result<(Arc<Self>, Arc<Shader>), CallbackFailure> {
        let bitmap = bitmap.ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
            &"Bitmap must be non-null".to_utf16_vec())))?;
        check_recycled(&bitmap, "Cannot create BitmapShader for recycled bitmap")?;
        let value = Arc::new(Self { bitmap, tile_x, tile_y, fields: Mutex::new(Fields {
            filter_mode: 0, filter_from_paint: false, direct: false, request_direct: false, max_aniso: 0 }) });
        let shader = Shader::from_factory(value.clone());
        Ok((value, shader))
    }
    /// Original current filter mode; no enum validation is added by Java.
    pub fn filter_mode(&self) -> i32 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).filter_mode }
    /// Original field commit/reset before same Shader.discardNativeInstance.
    pub fn set_filter_mode(&self, shader: &Shader, mode: i32) {
        let changed = { let mut f = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if mode == f.filter_mode { false } else { f.filter_mode = mode; f.max_aniso = 0; true } };
        if changed { shader.discard_native_instance(); }
    }
    /// Original ignored nonpositive anisotropy and unchanged-value branch.
    pub fn set_max_anisotropy(&self, shader: &Shader, value: i32) {
        let changed = { let mut f = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if value <= 0 || value == f.max_aniso { false } else { f.max_aniso = value; f.filter_mode = 0; true } };
        if changed { shader.discard_native_instance(); }
    }
    /// Original getMaxAnisotropy field.
    pub fn max_anisotropy(&self) -> i32 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).max_aniso }
    /// Original synchronized direct-sampling request then ordinary false-filter getter.
    pub(super) fn native_instance_with_direct_sampling(&self, shader: &Shader)
        -> Result<NativeShader, CallbackFailure> {
        shader.native_instance_with_request(false, || {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).request_direct = true;
        })
    }
}
fn check_recycled(bitmap: &ShaderBitmapSource, message: &str) -> Result<(), CallbackFailure> {
    if bitmap.is_recycled() { Err(native_throwable_sdk::illegal_state_message(Some(
        &message.to_utf16_vec()))) } else { Ok(()) }
}
impl ShaderFactory for BitmapShader {
    fn should_discard(&self, filter: bool) -> Result<bool, CallbackFailure> {
        let f = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(f.direct != f.request_direct || (f.filter_mode == 0 && f.filter_from_paint != filter))
    }
    unsafe fn create(&self, matrix: usize, filter: bool, bitmaps: &mut ShaderBitmaps) -> Result<*mut c_void, CallbackFailure> {
        const RECYCLED: &str = "BitmapShader's bitmap has been recycled";
        check_recycled(&self.bitmap, RECYCLED)?;
        let (linear, direct, aniso) = {
            let mut f = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let linear = if f.filter_mode == 0 { f.filter_from_paint = filter; filter } else { f.filter_mode == 2 };
            f.direct = f.request_direct;
            f.request_direct = false;
            (linear, f.direct, f.max_aniso)
        };
        let mut output = std::ptr::null_mut();
        let capture = |peer| native_hwui_shader_bitmap(matrix, peer, self.tile_x, self.tile_y,
            linear, direct, aniso, &mut output);
        #[cfg(native_framework_libcore)]
        let valid = self.bitmap.with_live_peer(RECYCLED, capture)?;
        #[cfg(not(native_framework_libcore))]
        let valid = {
            let mut valid = true;
            let mut capture = capture;
            self.bitmap.with_native_peer(&mut |peer| { valid = capture(peer); })?;
            valid
        };
        if !valid { return Err(native_throwable_sdk::illegal_argument_message(None)); }
        #[cfg(native_framework_libcore)]
        if self.bitmap.is_mutable() {
            bitmaps.push(self.bitmap.clone());
        }
        #[cfg(not(native_framework_libcore))]
        let _ = bitmaps;
        Ok(output)
    }
    fn check_software(&self, on_hw_feature: &mut dyn FnMut() -> Result<bool, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        if self.bitmap.config()? == Some(7) && on_hw_feature()? {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Software rendering doesn't support hardware bitmaps".to_utf16_vec())));
        }
        Ok(())
    }
}
extern "C" {
    // ABI-INTEROP: BitmapShader_constructor
    fn native_hwui_shader_bitmap(matrix: usize, bitmap: *mut c_void, x: i32, y: i32,
        filter: bool, direct: bool, aniso: i32, output: *mut *mut c_void) -> bool;
}
