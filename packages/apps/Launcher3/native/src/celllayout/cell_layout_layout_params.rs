// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CellLayoutLayoutParams subclass on the SAME MarginLayoutParams.
//! Coordinates belong to this declaring class; width/height/margins remain the
//! original Framework base fields, not duplicated in an APP layout DTO.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;

use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext,LayoutParams,LayoutParamsClass};
use std::cell::RefCell;

#[derive(Clone)]
pub struct GridFields {
    pub cell_x:i32,pub cell_y:i32,pub tmp_cell_x:i32,pub tmp_cell_y:i32,
    pub use_tmp_coords:bool,pub cell_h_span:i32,pub cell_v_span:i32,
    pub is_locked_to_grid:bool,pub can_reorder:bool,pub x:i32,pub y:i32,pub dropped:bool,
}
impl Default for GridFields {
    fn default()->Self{Self{cell_x:0,cell_y:0,tmp_cell_x:0,tmp_cell_y:0,
        use_tmp_coords:false,cell_h_span:1,cell_v_span:1,is_locked_to_grid:true,
        can_reorder:true,x:0,y:0,dropped:false}}
}
pub struct CellLayoutLayoutParams {fields:RefCell<GridFields>}
/// Copy-only original setup scalars, retaining their existing evaluation/read order.
#[derive(Clone,Copy)]
pub struct SetupMetrics {pub cell:[i32;2],pub scale:[f32;2],pub border:[i32;2]}
static CLASS: LayoutParamsClass<CellLayoutLayoutParams> =
    LayoutParamsClass::new("com.android.launcher3.celllayout.CellLayoutLayoutParams");

impl CellLayoutLayoutParams {
    pub fn new_layout_params(cell_x:i32,cell_y:i32,cell_h_span:i32,cell_v_span:i32)
        ->Result<LayoutParams,CallbackFailure>{
        let fields = Self { fields: RefCell::new(GridFields {
            cell_x, cell_y, cell_h_span, cell_v_span, ..GridFields::default()
        }) };
        LayoutParams::new_margin_subclass(-1, -1, CLASS.declare(fields))
    }

    pub fn from_xml(context:&ConstructorContext,attributes:&native_system_resources_client::XmlParserSdkView)
        -> Result<LayoutParams, CallbackFailure> {
        let fields = Self { fields: RefCell::new(GridFields::default()) };
        LayoutParams::margin_subclass_from_xml(context, attributes, CLASS.declare(fields))
    }

    /// The caller selects the original static copy overload.
    pub fn copied(source: &LayoutParams, source_is_same_class: bool) -> Result<LayoutParams, CallbackFailure> {
        let fields = Self { fields: RefCell::new(GridFields::default()) };
        let result = LayoutParams::copy_margin_subclass(source, source_is_same_class, CLASS.declare(fields))?;
        if source_is_same_class {
            let value = Self::with(source, |source| Ok(source.fields.borrow().clone()))?;
            Self::with(&result, |target| {
                let mut fields = target.fields.borrow_mut();
                fields.cell_x = value.cell_x;
                fields.cell_y = value.cell_y;
                fields.cell_h_span = value.cell_h_span;
                fields.cell_v_span = value.cell_v_span;
                fields.tmp_cell_x = value.tmp_cell_x;
                fields.tmp_cell_y = value.tmp_cell_y;
                fields.use_tmp_coords = value.use_tmp_coords;
                Ok(())
            })?;
        }
        Ok(result)
    }

    pub(crate) fn is_declared(params: &LayoutParams) -> Result<bool, CallbackFailure> {
        CLASS.with(params, |fields| Ok(fields.is_some()))
    }

    pub fn with<R>(params:&LayoutParams,call:impl FnOnce(&Self)->Result<R,CallbackFailure>)
        ->Result<R,CallbackFailure>{
        CLASS.with(params, |fields| {
            let fields = fields.ok_or_else(|| native_throwable_sdk::class_cast_message(Some(
                &"LayoutParams cannot be cast to CellLayoutLayoutParams".to_utf16_vec())))?;
            call(fields)
        })
    }
    pub fn fields(&self)->GridFields{self.fields.borrow().clone()}
    pub fn set_cell_x(&self,value:i32){self.fields.borrow_mut().cell_x=value;}
    pub fn set_cell_y(&self,value:i32){self.fields.borrow_mut().cell_y=value;}
    pub fn set_tmp_cell_x(&self,value:i32){self.fields.borrow_mut().tmp_cell_x=value;}
    pub fn set_tmp_cell_y(&self,value:i32){self.fields.borrow_mut().tmp_cell_y=value;}
    pub fn set_can_reorder(&self,value:bool){self.fields.borrow_mut().can_reorder=value;}
    pub fn set_dropped(&self,value:bool){self.fields.borrow_mut().dropped=value;}
    pub fn set_span(&self,x:i32,y:i32){let mut fields=self.fields.borrow_mut();fields.cell_h_span=x;fields.cell_v_span=y;}
    pub fn set_locked_to_grid(&self,value:bool){self.fields.borrow_mut().is_locked_to_grid=value;}
    /// Original setup overload with the original Java float arithmetic and
    /// Math.round, including grid-unlocked's complete no-op and optional inset.
    pub fn setup(&self,params:&LayoutParams,metrics:SetupMetrics,
        invert_horizontally:bool,col_count:i32,_row_count:i32,
        inset:Option<[i32;4]>)->Result<(),CallbackFailure>{
        let SetupMetrics{cell:[cell_width,cell_height],scale,border}=metrics;
        let mut fields=self.fields.borrow_mut();
        if !fields.is_locked_to_grid{return Ok(());}
        let mut cell_x=if fields.use_tmp_coords{fields.tmp_cell_x}else{fields.cell_x};
        let cell_y=if fields.use_tmp_coords{fields.tmp_cell_y}else{fields.cell_y};
        if invert_horizontally{cell_x=col_count.wrapping_sub(cell_x).wrapping_sub(fields.cell_h_span);}
        let h_border=fields.cell_h_span.wrapping_sub(1).wrapping_mul(border[0]);
        let v_border=fields.cell_v_span.wrapping_sub(1).wrapping_mul(border[1]);
        let total_width=fields.cell_h_span.wrapping_mul(cell_width).wrapping_add(h_border) as f32/scale[0];
        let total_height=fields.cell_v_span.wrapping_mul(cell_height).wrapping_add(v_border) as f32/scale[1];
        let margins=params.margins()?;
        let mut width=native_java_math_sdk::round_float(total_width).wrapping_sub(margins[0]).wrapping_sub(margins[2]);
        let mut height=native_java_math_sdk::round_float(total_height).wrapping_sub(margins[1]).wrapping_sub(margins[3]);
        fields.x=margins[0].wrapping_add(cell_x.wrapping_mul(cell_width))
            .wrapping_add(cell_x.wrapping_mul(border[0]));
        fields.y=margins[1].wrapping_add(cell_y.wrapping_mul(cell_height))
            .wrapping_add(cell_y.wrapping_mul(border[1]));
        if let Some(inset)=inset{
            fields.x=fields.x.wrapping_add(inset[0]);fields.y=fields.y.wrapping_add(inset[1]);
            width=width.wrapping_sub(inset[0].wrapping_add(inset[2]));
            height=height.wrapping_sub(inset[1].wrapping_add(inset[3]));
        }
        params.set_size_fields(width,height)?;
        Ok(())
    }
}
