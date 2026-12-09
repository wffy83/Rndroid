// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IconShape class-static selection for the normal process initializer.
//! Reveal animators are not implied by the selected XML/Region initialization.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_drawable_client::Drawable;
use native_graphics_path_sdk::{Direction,Path};
use native_graphics_region_sdk::{Op,Region,RegionIterator};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{ClassifiedXmlResourceError,Resources};
use std::sync::Arc;

enum Shape { Circle, RoundedSquare(f32), TearDrop(f32), Squircle(f32) }
pub struct IconShape {
    shape:Shape,
    // Original PathShape.mTmpPath, constructed even when init only calls
    // addToPath with a different Path. RoundedSquare has no PathShape base.
    _temporary_path:Option<Path>,
}
impl IconShape {
    fn create(shape:Shape)->Result<Arc<Self>,CallbackFailure>{
        let temporary_path=if matches!(shape,Shape::RoundedSquare(_)){None}else{Some(Path::new()?)};
        Ok(Arc::new(Self{shape,_temporary_path:temporary_path}))
    }
    pub fn get_shape()->Result<Arc<Self>,CallbackFailure>{
        let fields=crate::image::class_fields()?;
        let (slot,_)=fields.icon_shape_fields();
        if let Some(shape)=slot.lock().unwrap().clone(){return Ok(shape);}
        // Original class initialization's Circle precedes pickBestShape.
        let circle=Self::create(Shape::Circle)?;
        let mut slot=slot.lock().unwrap();
        let selected=slot.get_or_insert(circle).clone();
        Ok(selected)
    }
    pub fn normalization_scale()->Result<f32,CallbackFailure>{
        Self::get_shape()?;
        let fields=crate::image::class_fields()?;
        let (_,scale)=fields.icon_shape_fields();
        let value=*scale.lock().unwrap();Ok(value)
    }
    pub fn enable_shape_detection(&self)->bool{matches!(self.shape,Shape::Circle)}
    /// Original selected addToPath implementations; all Path geometry remains
    /// in the original shared owner, not an APP raster/Region approximation.
    pub fn add_to_path(&self,path:&Path,x:f32,y:f32,r:f32)->Result<(),CallbackFailure>{
        let (cx,cy)=(r+x,r+y);
        match self.shape{
            Shape::Circle=>path.add_circle(cx,cy,r,Some(Direction::Clockwise)),
            Shape::RoundedSquare(ratio)=>path.add_round_rect([cx-r,cy-r,cx+r,cy+r],r*ratio,r*ratio,
                Some(Direction::Clockwise)),
            Shape::TearDrop(ratio)=>{
                let short=r*ratio;
                path.add_round_rect_radii([cx-r,cy-r,cx+r,cy+r],Some(&[r,r,r,r,short,short,r,r]),
                    Some(Direction::Clockwise))
            },
            Shape::Squircle(ratio)=>{
                let control=r-r*ratio;
                path.move_to(cx,cy-r)?;
                left_curve(path,cx,cy,r,control)?;
                right_curve(path,cx,cy,r,control)?;
                left_curve(path,cx,cy,-r,-control)?;
                right_curve(path,cx,cy,-r,-control)?;
                path.close()
            },
        }
    }
    pub fn init(application:&InwardApplicationContext)->Result<(),CallbackFailure>{
        Self::get_shape()?;
        let source=application.rooted()?;
        let context=Context::from_borrowed(source.as_abi());
        unsafe{Self::pick_best_shape(&context)}
    }
    unsafe fn pick_best_shape(context:&Context)->Result<(),CallbackFailure>{
        let size=200;
        let full=Region::from_bounds([0,0,size,size])?;
        let icon_region=Region::new()?;
        let background=native_drawable_client::color_drawable(0xff00_0000)?;
        let foreground=native_drawable_client::color_drawable(0xff00_0000)?;
        let drawable=Drawable::new_adaptive(Some(&background),Some(&foreground),None)?;
        drawable.set_bounds([0,0,size,size])?;
        icon_region.set_path(Some(&drawable.adaptive_mask()?),Some(&full))?;
        let shape_path=Path::new()?;
        let shape_region=Region::new()?;
        let mut min_area=i32::MAX;
        let mut closest=None;
        for shape in all_shapes(context)?{
            shape_path.reset()?;
            shape.add_to_path(&shape_path,0.,0.,size as f32/2.)?;
            shape_region.set_path(Some(&shape_path),Some(&full))?;
            shape_region.op(Some(&icon_region),Some(Op::Xor))?;
            let area=area(&shape_region)?;
            if area<min_area{min_area=area;closest=Some(shape);}
        }
        let fields=crate::image::class_fields()?;
        let (slot,scale)=fields.icon_shape_fields();
        if let Some(closest)=closest{
            let old=slot.lock().unwrap().replace(closest);drop(old);
        }
        // This original assignment follows sInstance and its bounds scan.
        // A failure does not roll back the previously published shape.
        let value=unsafe { crate::icons::icon_normalizer::normalize_adaptive_icon(&drawable,size,|_|{}) }?;
        *scale.lock().unwrap()=value;
        Ok(())
    }
}
fn left_curve(path:&Path,cx:f32,cy:f32,r:f32,control:f32)->Result<(),CallbackFailure>{
    path.cubic_to(cx-control,cy-r,cx-r,cy-control,cx-r,cy)
}
fn right_curve(path:&Path,cx:f32,cy:f32,r:f32,control:f32)->Result<(),CallbackFailure>{
    path.cubic_to(cx-r,cy+control,cx-control,cy+r,cx,cy+r)
}
fn area(region:&Region)->Result<i32,CallbackFailure>{
    let iterator=RegionIterator::new(Some(region))?;
    let mut rect=[0;4];let mut result=0i32;
    while iterator.next(&mut rect)?{result=result.wrapping_add(rect[2].wrapping_sub(rect[0])
        .wrapping_mul(rect[3].wrapping_sub(rect[1])));}
    Ok(result)
}
fn all_shapes(context:&Context)->Result<Vec<Arc<IconShape>>,CallbackFailure>{
    (||{
        let resources=context.context_resources().map_err(|error|error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        all_shapes_from_resources(context,&resources)
    })().map_err(wrap_checked_xml)
}
fn all_shapes_from_resources(context:&Context,resources:&Resources)->Result<Vec<Arc<IconShape>>,CallbackFailure>{
    let mut parser=resources.xml(crate::r::FOLDER_SHAPES).map_err(|error|error.into_callback_failure())?;
    let parsed=(||{
        let root=loop{
            let event=parser.next_event_typed().map_err(xml_failure)?;
            if event.event_type==3||event.event_type==1||event.name.as_deref()==Some("shapes"){break event;}
        };
        let mut result=Vec::new();
        loop{
            let event=parser.next_event_typed().map_err(xml_failure)?;
            if event.event_type==1||event.event_type==3&&event.depth<=root.depth{break;}
            if event.event_type!=2{continue;}
            let mut array=context.theme()?.obtain_styled_attributes_xml_classified(
                &mut parser,&[crate::r::FOLDERICONRADIUS],0,0)?;
            let radius=array.get_float_classified(0,1.)?;
            let kind=match event.name.as_deref(){
                Some("Circle")=>Shape::Circle,
                Some("RoundedSquare")=>Shape::RoundedSquare(radius),
                Some("TearDrop")=>Shape::TearDrop(radius),
                Some("Squircle")=>Shape::Squircle(radius),
                other=>return Err(native_throwable_sdk::illegal_argument_message(Some(&format!(
                    "Invalid shape type: {}",other.unwrap_or("null")).to_utf16_vec()))),
            };
            let shape=IconShape::create(kind)?;
            array.recycle_classified()?;
            result.push(shape);
        }
        Ok::<_,CallbackFailure>(result)
    })();
    // Original try-with-resources closes on checked/unchecked failures too;
    // TypedArray.recycle above is intentionally not a finally.
    parser.close();parsed
}
fn xml_failure(error:ClassifiedXmlResourceError)->CallbackFailure{
    match error{ClassifiedXmlResourceError::Parser(error)|ClassifiedXmlResourceError::Resource(error)=>
        error.into_callback_failure()}
}
fn wrap_checked_xml(error:CallbackFailure)->CallbackFailure{
    let membership=native_throwable_sdk::borrowed_readout(&error)
        .and_then(|readout|unsafe{readout.root()})
        .and_then(|root|unsafe{root.description.as_ref()})
        .and_then(|description|description.catch_membership());
    if matches!(membership,Some(native_throwable_sdk::CatchMembership::IOException|
        native_throwable_sdk::CatchMembership::EndOfFile|
        native_throwable_sdk::CatchMembership::XmlPullParser)){
        native_throwable_sdk::runtime_exception_declared_cause("java.lang.RuntimeException",&error)
    }else{error}
}
