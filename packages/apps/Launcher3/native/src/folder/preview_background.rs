// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PreviewBackground's default instance fields needed by CellLayout.
//! Folder accept/setup/reveal is not selected by this inactive leave-behind.
use native_handler_runtime::CallbackFailure;
use native_graphics_paint_client::{Paint,PorterDuffMode,PorterDuffXfermode};
use native_graphics_matrix_sdk::Matrix;
use native_graphics_path_sdk::Path;
use std::cell::Cell;
pub struct PreviewBackground{
    pub delegate_cell_x:Cell<i32>,pub delegate_cell_y:Cell<i32>,
    _shadow_xfermode:PorterDuffXfermode,_shader_matrix:Matrix,_path:Path,_paint:Paint,
    pub scale:Cell<f32>,pub stroke_alpha:Cell<i32>,pub shadow_alpha:Cell<i32>,pub is_clipping:Cell<bool>,
}
impl PreviewBackground{
    pub fn new()->Result<Self,CallbackFailure>{
        let shadow=PorterDuffXfermode::new(Some(PorterDuffMode::DstOut))?;
        let matrix=Matrix::new()?;let path=Path::new()?;let paint=Paint::new(1)?;
        Ok(Self{delegate_cell_x:Cell::new(0),delegate_cell_y:Cell::new(0),
            _shadow_xfermode:shadow,_shader_matrix:matrix,_path:path,_paint:paint,
            scale:Cell::new(1.),stroke_alpha:Cell::new(255),shadow_alpha:Cell::new(255),is_clipping:Cell::new(true)})
    }
}
