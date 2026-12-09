// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Iconloader GraphicsUtils consumers selected by normal DeviceProfile.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_context_sdk::Context;
use native_graphics_path_sdk::Path;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{Resources,Theme};

/// Same default sOnNewBitmapRunnable. The only original production setter is
/// BitmapCreationCheck.startTracking behind its final ENABLED=false constant.
pub fn note_new_bitmap_created(){}

/// Original GraphicsUtils.flattenBitmap: BAOS(size) is outside the IOException
/// catch, compress false is ignored, and flush/close/toByteArray run in order.
/// No PNG encoder or byte-buffer growth implementation exists in the APP.
pub fn flatten_bitmap(bitmap:&native_bitmap_client::Bitmap)->Result<Option<Vec<u8>>,CallbackFailure>{
    let size=bitmap.width()?.wrapping_mul(bitmap.height()?).wrapping_mul(4);
    let output=native_byte_array_output_stream_client::ByteArrayOutputStream::with_capacity(size)?;
    let result=(||{
        let _compressed=bitmap.compress(Some(native_bitmap_client::CompressFormat::Png),100,Some(&output))?;
        output.flush()?;output.close()?;output.to_byte_array()
    })();
    match result{
        Ok(bytes)=>Ok(Some(bytes)),
        Err(error)if native_throwable_sdk::has_catch_membership(&error,native_throwable_sdk::CatchMembership::IOException)=>{
            native_log_output::warning_nullable(native_log_output::MAIN,
                Some(&"GraphicsUtils".to_utf16_vec()),
                Some(&"Could not write bitmap".to_utf16_vec()))?;
            Ok(None)
        },
        Err(error)=>Err(error),
    }
}

/// Original getShapePath's DEFAULT_DOT_SIZE=100 invocation. Original Framework
/// resources contain android:string/config_icon_mask, selected through the
/// SAME IconProvider class-static ID, then this Context's overlaid string.
pub fn get_dot_shape_path(context:&Context)->Result<Path,CallbackFailure>{
    let resources=context.context_resources().map_err(|error|error.into_callback_failure())?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    shape_path(&resources,100)
}
/// Original getShapePath after its actual caller's getContext/getResources.
/// The Resources is the same themed/overlaid receiver, not Application's copy.
pub fn shape_path(resources:&Resources,size:i32)->Result<Path,CallbackFailure>{
    let mask=crate::icons::icon_provider::IconProvider::config_icon_mask_res_id()?;
    if mask!=0{
        let data=resources.text(mask).map_err(|error|error.into_callback_failure())?;
        if let Some(path)=crate::androidx::path_parser::create_path_from_path_data(Some(&data))?{
            if size!=100{
                let matrix=native_graphics_matrix_sdk::Matrix::new()?;
                let scale=size as f32/100.;matrix.set_scale(scale,scale)?;
                {path.transform(&matrix,None)?;}
            }
            return Ok(path);
        }
    }
    let background=native_drawable_client::color_drawable(0xff00_0000)?;
    let foreground=native_drawable_client::color_drawable(0xff00_0000)?;
    let drawable=native_drawable_client::Drawable::new_adaptive(Some(&background),Some(&foreground),None)?;
    drawable.set_bounds([0,0,size,size])?;
    Path::copy_of(Some(&drawable.adaptive_mask()?))
}
/// Original GraphicsUtils.getFloat using the same Context's Theme.
pub fn float_attr(theme:&Theme,attribute:u32,default:f32)->Result<f32,CallbackFailure>{
    let mut array=theme.obtain_styled_attributes_null_classified(&[attribute],0,0)?;
    let value=array.get_float_classified(0,default)?;
    array.recycle_classified()?;
    Ok(value)
}
/// Original GraphicsUtils.getAttrColor on the same themed Context receiver.
pub fn attr_color(theme:&Theme,attribute:u32)->Result<i32,CallbackFailure>{
    let mut array=theme.obtain_styled_attributes_null_classified(&[attribute],0,0)?;
    let value=array.get_color(0,0)?;
    array.recycle_classified()?;
    Ok(value)
}
