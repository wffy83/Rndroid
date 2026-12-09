// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#[cfg(native_framework_libcore)]
use crate::native_color_space;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use std::ffi::c_char;
type ErrorReceiver=unsafe extern "C" fn(*mut c_void,*const u8,usize);
struct Builder {
    native: *mut c_void,
    #[cfg(native_framework_libcore)]
    inputs: std::collections::HashMap<Vec<u8>, ShaderBitmaps>,
}
unsafe impl Send for Builder {}
impl Drop for Builder { fn drop(&mut self) { unsafe { native_hwui_runtime_shader_release(self.native); } } }
/// Original RuntimeShader's owned SkRuntimeShaderBuilder. Shader's cached peer
/// remains in its superclass; the builder retains native input shader content
/// as original HWUI does, without a second graph/engine or Arc self cycle.
pub struct RuntimeShader { builder: Mutex<Builder>, _space:native_color_space::HeaderColor }
impl RuntimeShader {
    /// Original super(sRGB) validation precedes nullable AGSL check and compiler.
    /// Compilation errors retain the original compiler message as typed IAE.
    /// The returned pair is the resident derived/base projection of this SAME
    /// original object. An escaping RuntimeShader reference retains both parts;
    /// no call may substitute another Shader as the superclass.
    pub fn new(program:Option<&[u16]>) -> Result<(Arc<Self>,Arc<Shader>),CallbackFailure> {
        let space=crate::native_color_space::color_space_for_id(0)?;
        space.native_instance()?;
        let program=program.ok_or_else(||npe("RuntimeShader requires a non-null AGSL string"))?;
        let program=modified_utf8(program)?;
        let mut error=None;
        let raw=unsafe { native_hwui_runtime_shader_create(program.as_ptr().cast(),
            (&mut error as *mut Option<CallbackFailure>).cast(),receive_error) };
        if let Some(error)=error { return Err(error); }
        let value=Arc::new(Self { builder: Mutex::new(Builder {
            native: raw,
            #[cfg(native_framework_libcore)]
            inputs: Default::default(),
        }), _space: space });
        let shader=Shader::from_factory(value.clone());
        Ok((value,shader))
    }
    /// Original float/array uniform validation; successful mutation then
    /// discards the same superclass peer. No discard occurs after native error.
    /// # Safety
    /// `shader` is the superclass returned alongside this RuntimeShader.
    pub unsafe fn set_float_uniform(&self,shader:&Shader,name:Option<&[u16]>,values:Option<&[f32]>,color:bool)
        -> Result<(),CallbackFailure> {
        let name=name.ok_or_else(||npe("The uniformName parameter must not be null"))?;
        let values=values.ok_or_else(||npe("The uniform values parameter must not be null"))?;
        let name=modified_utf8(name)?;
        self.update_builder(shader, |builder, error| {
            native_hwui_runtime_shader_float(builder.native, name.as_ptr().cast(), values.as_ptr(),
                values.len(), color, (error as *mut Option<CallbackFailure>).cast(), receive_error);
        })
    }
    /// Original integer scalar/array uniform uses the same builder validation.
    /// # Safety
    /// `shader` is the superclass returned alongside this RuntimeShader.
    pub unsafe fn set_int_uniform(&self,shader:&Shader,name:Option<&[u16]>,values:Option<&[i32]>)
        -> Result<(),CallbackFailure> {
        let name=name.ok_or_else(||npe("The uniformName parameter must not be null"))?;
        let values=values.ok_or_else(||npe("The uniform values parameter must not be null"))?;
        let name=modified_utf8(name)?;
        self.update_builder(shader, |builder, error| {
            native_hwui_runtime_shader_int(builder.native, name.as_ptr().cast(), values.as_ptr(),
                values.len(), (error as *mut Option<CallbackFailure>).cast(), receive_error);
        })
    }
    /// Original Color.valueOf(int) components; no unnecessary extended conversion.
    /// # Safety
    /// `shader` is the superclass returned alongside this RuntimeShader.
    pub unsafe fn set_color_int_uniform(&self,shader:&Shader,name:Option<&[u16]>,color:u32) -> Result<(),CallbackFailure> {
        self.set_float_uniform(shader,name,Some(&crate::native_color_space::components_for_long((color as u64)<<32)),true)
    }
    /// Original Color.valueOf(long).convert(EXTENDED_SRGB) before name check.
    /// # Safety
    /// `shader` is the superclass returned alongside this RuntimeShader.
    pub unsafe fn set_color_long_uniform(&self,shader:&Shader,name:Option<&[u16]>,color:u64) -> Result<(),CallbackFailure> {
        let values=crate::native_color_space::packed_color_to_extended_srgb(color)?;
        self.set_float_uniform(shader,name,Some(&values),true)
    }
    /// Original nullable Color object check/conversion before uniform-name check.
    /// # Safety
    /// `shader` is the superclass returned alongside this RuntimeShader.
    pub unsafe fn set_color_uniform(&self,shader:&Shader,name:Option<&[u16]>,color:Option<([f32;4],&crate::native_color_space::HeaderColor)>)
        -> Result<(),CallbackFailure> {
        let (values,space)=color.ok_or_else(||npe("The color parameter must not be null"))?;
        let values=crate::native_color_space::components_to_extended_srgb(values,space)?;
        self.set_float_uniform(shader,name,Some(&values),true)
    }
    /// Original setInputShader: actual child getter then mature builder capture,
    /// successful mutation discards this same superclass peer. Native builder
    /// retains the child SkShader; the Java map is only GC heap tracking and
    /// does not refresh child Shader fields on later RuntimeShader creation.
    /// # Safety
    /// `shader` is the superclass returned alongside this RuntimeShader.
    pub unsafe fn set_input_shader(&self,shader:&Shader,name:Option<&[u16]>,child:Option<&Shader>) -> Result<(),CallbackFailure> {
        let name=name.ok_or_else(||npe("The shaderName parameter must not be null"))?;
        let child=child.ok_or_else(||npe("The shader parameter must not be null"))?;
        self.set_input_native(shader,name,child.native_instance(false)?)
    }
    /// Original BitmapShader direct-sampling getter at the same input-buffer site.
    /// # Safety
    /// `shader` and the child Shader are paired with their original runtime and bitmap owners.
    pub unsafe fn set_input_buffer(&self,shader:&Shader,name:Option<&[u16]>,child:Option<(&BitmapShader,&Shader)>)
        -> Result<(),CallbackFailure> {
        let name=name.ok_or_else(||npe("The shaderName parameter must not be null"))?;
        let (bitmap,child)=child.ok_or_else(||npe("The shader parameter must not be null"))?;
        self.set_input_native(shader,name,bitmap.native_instance_with_direct_sampling(child)?)
    }
    fn set_input_native(&self, shader: &Shader, name: &[u16], child: NativeShader)
        -> Result<(), CallbackFailure> {
        let name=modified_utf8(name)?;
        self.update_builder(shader, |builder, error| {
            unsafe { native_hwui_runtime_shader_input(builder.native, name.as_ptr().cast(),
                child.as_ptr(), (error as *mut Option<CallbackFailure>).cast(), receive_error); }
            #[cfg(native_framework_libcore)]
            if error.is_none() {
                if child.bitmaps().is_empty() {
                    builder.inputs.remove(&name);
                } else {
                    builder.inputs.insert(name, child.bitmaps().to_vec());
                }
            }
        })
    }

    fn lock_builder(&self) -> std::sync::MutexGuard<'_, Builder> {
        self.builder.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn update_builder(&self, shader: &Shader, update: impl FnOnce(&mut Builder, &mut Option<CallbackFailure>))
        -> Result<(), CallbackFailure> {
        // Peer creation and mutation both acquire Shader before Builder.
        shader.update_native_instance(|| {
            let mut error = None::<CallbackFailure>;
            let mut builder = self.lock_builder();
            update(&mut builder, &mut error);
            error.map_or(Ok(()), Err)
        })
    }
}
impl ShaderFactory for RuntimeShader {
    fn color_space(&self)->Option<&crate::native_color_space::HeaderColor>{Some(&self._space)}
    unsafe fn create(&self,matrix:usize,_filter:bool,bitmaps:&mut ShaderBitmaps)->Result<*mut c_void,CallbackFailure> {
        let builder = self.lock_builder();
        let raw = native_hwui_runtime_shader_make(builder.native, matrix);
        if raw.is_null() { return Err(native_throwable_sdk::illegal_argument_message(None)); }
        #[cfg(native_framework_libcore)]
        for input in builder.inputs.values() {
            bitmaps.extend_from_slice(input);
        }
        #[cfg(not(native_framework_libcore))]
        let _ = bitmaps;
        Ok(raw)
    }
    fn check_software(&self,on_hw:&mut dyn FnMut()->Result<bool,CallbackFailure>)->Result<(),CallbackFailure> {
        if on_hw()? { return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Software rendering doesn't support RuntimeShader".to_utf16_vec()))); }
        Ok(())
    }
}
impl RuntimeShaderBuilder for RuntimeShader {
    #[cfg(not(native_framework_libcore))]
    unsafe fn with_native_shader_builder(&self, capture: &mut dyn FnMut(*mut c_void)) {
        let builder = self.lock_builder();
        capture(builder.native);
    }

    #[cfg(native_framework_libcore)]
    unsafe fn with_native_shader_builder(&self,
        capture: &mut dyn FnMut(*mut c_void, &[super::ShaderBitmapSource])) {
        let builder = self.lock_builder();
        let inputs: Vec<_> = builder.inputs.values().flatten().cloned().collect();
        capture(builder.native, &inputs);
    }
}
fn npe(message:&str)->CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(&message.to_utf16_vec()))
}
fn modified_utf8(text:&[u16])->Result<Vec<u8>,CallbackFailure> {
    let mut bytes=Vec::new();
    let capacity=text.len().checked_mul(3).and_then(|size|size.checked_add(1))
        .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
    bytes.try_reserve_exact(capacity).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    for &unit in text {
        if unit!=0 && unit<0x80 { bytes.push(unit as u8); }
        else if unit<0x800 { bytes.extend_from_slice(&[0xc0|(unit>>6) as u8,0x80|(unit&63) as u8]); }
        else { bytes.extend_from_slice(&[0xe0|(unit>>12) as u8,0x80|((unit>>6)&63) as u8,0x80|(unit&63) as u8]); }
    }
    bytes.push(0);
    Ok(bytes)
}
// Original compiler/SkRuntime builder error is delivered at its original IAE
// site; this language callback does not stringify an existing Throwable.
// ABI-INTEROP: RuntimeShader_createShaderBuilder
unsafe extern "C" fn receive_error(context:*mut c_void,message:*const u8,length:usize) {
    let bytes=std::slice::from_raw_parts(message,length);
    let mut units=Vec::new();
    let failure=if units.try_reserve_exact(bytes.len()).is_err() {
        native_throwable_sdk::out_of_memory_failure()
    } else {
        // Native compiler text plus ScopedUtfChars parameter bytes: preserve
        // modified-UTF8 NUL and surrogate units, without a lossy UTF8 String or
        // an infallibly growing temporary buffer at this error boundary.
        let mut index=0;
        while index<bytes.len() {
            let byte=bytes[index];
            let (width,value)=if byte<0x80 { (1,u32::from(byte)) }
                else if byte&0xe0==0xc0 && index+1<bytes.len() && bytes[index+1]&0xc0==0x80 {
                    (2,(u32::from(byte&31)<<6)|u32::from(bytes[index+1]&63))
                } else if byte&0xf0==0xe0 && index+2<bytes.len()
                    && bytes[index+1]&0xc0==0x80 && bytes[index+2]&0xc0==0x80 {
                    (3,(u32::from(byte&15)<<12)|(u32::from(bytes[index+1]&63)<<6)|u32::from(bytes[index+2]&63))
                } else if byte&0xf8==0xf0 && index+3<bytes.len()
                    && bytes[index+1]&0xc0==0x80 && bytes[index+2]&0xc0==0x80 && bytes[index+3]&0xc0==0x80 {
                    (4,(u32::from(byte&7)<<18)|(u32::from(bytes[index+1]&63)<<12)
                        |(u32::from(bytes[index+2]&63)<<6)|u32::from(bytes[index+3]&63))
                } else { (1,0xfffd) };
            if value<=0xffff { units.push(value as u16); }
            else if value<=0x10ffff { let value=value-0x10000;
                units.extend_from_slice(&[0xd800|(value>>10) as u16,0xdc00|(value&1023) as u16]); }
            else { units.push(0xfffd); }
            index+=width;
        }
        native_throwable_sdk::illegal_argument_message(Some(&units))
    };
    *context.cast::<Option<CallbackFailure>>()=Some(failure);
}
extern "C" {
    // ABI-INTEROP: RuntimeShader_createShaderBuilder
    fn native_hwui_runtime_shader_create(program:*const c_char,context:*mut c_void,receive:ErrorReceiver)->*mut c_void;
    // ABI-INTEROP: SkRuntimeShaderBuilder_delete
    fn native_hwui_runtime_shader_release(builder:*mut c_void);
    // ABI-INTEROP: RuntimeShader_create
    fn native_hwui_runtime_shader_make(builder:*mut c_void,matrix:usize)->*mut c_void;
    // ABI-INTEROP: UpdateFloatUniforms
    fn native_hwui_runtime_shader_float(builder:*mut c_void,name:*const c_char,values:*const f32,count:usize,color:bool,
        context:*mut c_void,receive:ErrorReceiver);
    // ABI-INTEROP: UpdateIntUniforms
    fn native_hwui_runtime_shader_int(builder:*mut c_void,name:*const c_char,values:*const i32,count:usize,
        context:*mut c_void,receive:ErrorReceiver);
    // ABI-INTEROP: RuntimeShader_updateShader
    fn native_hwui_runtime_shader_input(builder:*mut c_void,name:*const c_char,child:*mut c_void,
        context:*mut c_void,receive:ErrorReceiver);
}
