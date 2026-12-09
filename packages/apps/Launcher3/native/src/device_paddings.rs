// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DevicePaddings XML consumer; typed attributes stay with the same
//! Context.Theme and parser. No APP-side XML/string decoding or padding cache.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{ClassifiedXmlResourceError,XmlResourceParser};

pub struct DevicePaddings{values:Vec<DevicePadding>}
pub struct DevicePadding{
    max_empty_space_px:i32,
    workspace_top:Option<PaddingFormula>,
    workspace_bottom:Option<PaddingFormula>,
    hotseat_bottom:Option<PaddingFormula>,
}
struct PaddingFormula{a:f32,b:f32,c:f32}
enum ReadFailure{Parser(CallbackFailure),Original(CallbackFailure)}
impl DevicePaddings{
    pub fn new(context:&Context,resource:u32)->Result<Self,CallbackFailure>{
        let resources=context.context_resources().map_err(|error|error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut parser=resources.xml(resource).map_err(|error|error.into_callback_failure())?;
        let read=(||{
            let mut values=Vec::new();
            // Fresh XmlBlock.Parser.getDepth() before next is zero.
            loop{
                let event=parser.next_event_typed().map_err(classify)?;
                if event.event_type==1||event.event_type==3&&event.depth<=0{break;}
                if event.event_type!=2||event.name.as_deref()!=Some("device-paddings"){continue;}
                let display_depth=event.depth;
                loop{
                    let event=parser.next_event_typed().map_err(classify)?;
                    if event.event_type==1||event.event_type==3&&event.depth<=display_depth{break;}
                    if event.event_type!=2||event.name.as_deref()!=Some("device-padding"){continue;}
                    let mut attributes=context.theme().map_err(ReadFailure::Original)?
                        .obtain_styled_attributes_xml_classified(&mut parser,&crate::r::DEVICEPADDING,0,0)
                        .map_err(ReadFailure::Original)?;
                    let max_empty_space_px=attributes.get_dimension_pixel_size(
                        crate::r::DEVICEPADDING_MAXEMPTYSPACE,0).map_err(ReadFailure::Original)?;
                    attributes.recycle_classified().map_err(ReadFailure::Original)?;
                    let mut padding=DevicePadding{max_empty_space_px,workspace_top:None,
                        workspace_bottom:None,hotseat_bottom:None};
                    let limit_depth=event.depth;
                    loop{
                        let event=parser.next_event_typed().map_err(classify)?;
                        if event.event_type==1||event.event_type==3&&event.depth<=limit_depth{break;}
                        if event.event_type!=2{continue;}
                        match event.name.as_deref(){
                            Some("workspaceTopPadding")=>padding.workspace_top=Some(PaddingFormula::read(context,&mut parser)
                                .map_err(ReadFailure::Original)?),
                            Some("workspaceBottomPadding")=>padding.workspace_bottom=Some(PaddingFormula::read(context,&mut parser)
                                .map_err(ReadFailure::Original)?),
                            Some("hotseatBottomPadding")=>padding.hotseat_bottom=Some(PaddingFormula::read(context,&mut parser)
                                .map_err(ReadFailure::Original)?),
                            _=>{},
                        }
                    }
                    // Quickstep's original Utilities.IS_DEBUG_DEVICE is false
                    // for this target. The subsequent original dereference is
                    // still real: missing formulas do not turn into zeros.
                    if padding.is_valid().map_err(ReadFailure::Original)?{values.push(padding);}
                    else{native_log_output::error(native_log_output::MAIN,"DevicePaddings","Invalid device padding found.");}
                }
            }
            Ok::<_,ReadFailure>(values)
        })();
        // XmlResourceParser.close is the original void close, before catches
        // and before sorting, including getter/unchecked failures.
        parser.close();
        let mut values=match read{
            Ok(values)=>values,
            Err(ReadFailure::Original(error))=>return Err(error),
            Err(ReadFailure::Parser(error))=>{
                log_parse_failure(&error)?;
                return Err(native_throwable_sdk::runtime_exception_declared_cause("java.lang.RuntimeException",&error));
            }
        };
        // Stable sort preserves encounter order at equal maxEmptySpace.
        values.sort_by_key(|padding|padding.max_empty_space_px);
        Ok(Self{values})
    }
    pub fn device_padding(&self,extra_space:i32)->Result<&DevicePadding,CallbackFailure>{
        for value in &self.values{if extra_space<=value.max_empty_space_px{return Ok(value);}}
        self.values.last().ok_or_else(||native_throwable_sdk::index_out_of_bounds_message(Some(
            &"Index -1 out of bounds for length 0".to_utf16_vec())))
    }
}
impl DevicePadding{
    pub fn max_empty_space_px(&self)->i32{self.max_empty_space_px}
    pub fn workspace_top_padding(&self,extra:i32)->Result<i32,CallbackFailure>{
        self.workspace_top.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure).map(|value|value.calculate(extra))
    }
    pub fn workspace_bottom_padding(&self,extra:i32)->Result<i32,CallbackFailure>{
        self.workspace_bottom.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure).map(|value|value.calculate(extra))
    }
    pub fn hotseat_bottom_padding(&self,extra:i32)->Result<i32,CallbackFailure>{
        self.hotseat_bottom.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure).map(|value|value.calculate(extra))
    }
    fn is_valid(&self)->Result<bool,CallbackFailure>{
        let top=self.workspace_top_padding(self.max_empty_space_px)?;
        let bottom=self.workspace_bottom_padding(self.max_empty_space_px)?;
        let hotseat=self.hotseat_bottom_padding(self.max_empty_space_px)?;
        let difference=top.wrapping_add(bottom).wrapping_add(hotseat).wrapping_sub(self.max_empty_space_px);
        // Original Math.abs(int): MIN_VALUE remains negative.
        let difference=if difference<0{difference.wrapping_neg()}else{difference};
        Ok(difference<=3)
    }
}
impl PaddingFormula{
    fn read(context:&Context,parser:&mut XmlResourceParser)->Result<Self,CallbackFailure>{
        let mut attributes=context.theme()?.obtain_styled_attributes_xml_classified(
            parser,&crate::r::DEVICEPADDINGFORMULA,0,0)?;
        let a=formula_value(&attributes,crate::r::DEVICEPADDINGFORMULA_A)?;
        let b=formula_value(&attributes,crate::r::DEVICEPADDINGFORMULA_B)?;
        let c=formula_value(&attributes,crate::r::DEVICEPADDINGFORMULA_C)?;
        attributes.recycle_classified()?;
        Ok(Self{a,b,c})
    }
    fn calculate(&self,extra:i32)->i32{
        native_java_math_sdk::round_float(self.a*(extra as f32-self.c)+self.b)
    }
}
fn formula_value(attributes:&native_system_resources_client::ThemedTypedArray,index:usize)
    ->Result<f32,CallbackFailure>{
    match attributes.get_type(index)?{
        5=>Ok(attributes.get_dimension_pixel_size(index,0)? as f32),
        4=>attributes.get_float_classified(index,0.0),
        _=>Ok(0.0),
    }
}
fn classify(error:ClassifiedXmlResourceError)->ReadFailure{
    match error{
        ClassifiedXmlResourceError::Parser(error)=>ReadFailure::Parser(error.into_callback_failure()),
        ClassifiedXmlResourceError::Resource(error)=>ReadFailure::Original(error.into_callback_failure()),
    }
}
fn log_parse_failure(error:&CallbackFailure)->Result<(),CallbackFailure>{
    let throwable = native_throwable_sdk::failure_throwable(error)
        .filter(native_throwable_sdk::FailureThrowable::has_context).ok_or_else(|| error.clone())?;
    native_log_output::write_failure_throwable(native_log_output::MAIN, 6,
        &"DevicePaddings".to_utf16_vec(),
        &"Failure parsing device padding layout.".to_utf16_vec(), &throwable).map(|_| ())
}
