// Copyright (C) 2017 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Selected AndroidX core 1.12 PathParser.createPathFromPathData implementation.
//! Parsing/command state belongs to this original bundled APP library. Actual
//! Path geometry and all its mutations remain in the shared Android Path owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_graphics_path_sdk::Path;
use native_handler_runtime::CallbackFailure;
use native_java_math_sdk as math;

struct Node{command:u16,values:Vec<f32>}

/// Original nullable result, including empty-string -> nonnull empty Path. The
/// Framework's similarly named parser has different validation/null/error rules.
pub fn create_path_from_path_data(data:Option<&[u16]>)->Result<Option<Path>,CallbackFailure>{
    let path=Path::new()?;
    let nodes=match data{Some(data)=>nodes(data)?,None=>return Ok(None)};
    match unsafe{nodes_to_path(&nodes,&path)}{
        Ok(())=>Ok(Some(path)),
        Err(error)=>{
            let mut message:Vec<u16>="Error in parsing ".to_utf16_vec();
            message.extend_from_slice(data.unwrap());
            Err(wrap_runtime(&message,error))
        }
    }
}
fn nodes(data:&[u16])->Result<Vec<Node>,CallbackFailure>{
    let mut output=Vec::new();let mut start=0;let mut end=1;
    while end<data.len(){
        end=next_start(data,end);
        let segment=trim(&data[start..end]);
        if !segment.is_empty(){
            let values=floats(segment)?;
            output.try_reserve(1).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            output.push(Node{command:segment[0],values});
        }
        start=end;end+=1;
    }
    if end-start==1&&start<data.len(){
        output.try_reserve(1).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        output.push(Node{command:data[start],values:Vec::new()});
    }
    Ok(output)
}
fn next_start(data:&[u16],mut end:usize)->usize{
    while end<data.len(){let c=data[end];
        if ((65..=90).contains(&c)||(97..=122).contains(&c))&&c!=101&&c!=69{return end;}
        end+=1;
    }end
}
fn trim(mut data:&[u16])->&[u16]{
    while data.first().map_or(false,|c|*c<=32){data=&data[1..];}
    while data.last().map_or(false,|c|*c<=32){data=&data[..data.len()-1];}
    data
}
fn floats(data:&[u16])->Result<Vec<f32>,CallbackFailure>{
    if data[0]==b'z' as u16||data[0]==b'Z' as u16{return Ok(Vec::new());}
    let mut result=Vec::new();
    result.try_reserve_exact(data.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    let mut start=1;
    while start<data.len(){
        let (end,keep)=extract(data,start);
        if start<end{
            match native_float_parse_client::parse_float(Some(&data[start..end])){
                Ok(value)=>result.push(value),
                Err(error)=>{
                    if !native_throwable_sdk::has_catch_membership(&error,
                        native_throwable_sdk::CatchMembership::NumberFormat){return Err(error);}
                    let mut message:Vec<u16>="error in parsing \"".to_utf16_vec();
                    message.extend_from_slice(data);message.push(34);
                    return Err(wrap_runtime(&message,error));
                }
            }
        }
        start=if keep{end}else{end+1};
    }
    Ok(result)
}
fn extract(data:&[u16],start:usize)->(usize,bool){
    let mut second_dot=false;let mut exponential=false;let mut at=start;
    while at<data.len(){
        let was_exponential=exponential;exponential=false;
        match data[at]{
            32|44=>return(at,false),
            45 if at!=start&&!was_exponential=>return(at,true),
            46=>{if second_dot{return(at,true);}second_dot=true;},
            101|69=>exponential=true,
            _=>{},
        }
        at+=1;
    }
    (at,false)
}
fn wrap_runtime(message:&[u16],error:CallbackFailure)->CallbackFailure{
    // Original catch(RuntimeException), not catch(Error) or a text-based guess.
    if !native_throwable_sdk::borrowed_readout(&error)
        .map_or(false,|readout|readout.operations.runtime_exception){return error;}
    match native_throwable_sdk::retained_cause(&error){
        Some(cause)=>native_throwable_sdk::runtime_exception_message_cause(Some(message),cause),
        None=>error,
    }
}
fn value(values:&[f32],index:usize)->Result<f32,CallbackFailure>{
    values.get(index).copied().ok_or_else(||native_throwable_sdk::array_index_out_of_bounds_message(
        Some(&format!("length={}; index={index}",values.len()).to_utf16_vec())))
}
unsafe fn nodes_to_path(nodes:&[Node],path:&Path)->Result<(),CallbackFailure>{
    let mut current=[0.0;6];let mut previous=b'm' as u16;
    for node in nodes{
        unsafe { add_command(path,&mut current,previous,node.command,&node.values) }?;
        previous=node.command;
    }
    Ok(())
}
unsafe fn add_command(path:&Path,current:&mut[f32;6],mut previous:u16,command:u16,values:&[f32])
    ->Result<(),CallbackFailure>{
    let [mut x,mut y,mut cx,mut cy,mut sx,mut sy]=*current;
    let mut increment=2;
    match command as u32{
        122|90=>{path.close()?;x=sx;y=sy;cx=sx;cy=sy;path.move_to(x,y)?;},
        104|72|118|86=>increment=1,
        99|67=>increment=6,
        115|83|113|81=>increment=4,
        97|65=>increment=7,
        _=>{},
    }
    let mut k=0;
    while k<values.len(){
        let v=|offset|value(values,k+offset);
        match command as u32{
            109=>{x+=v(0)?;y+=v(1)?;if k>0{path.r_line_to(v(0)?,v(1)?)?;}
                else{path.r_move_to(v(0)?,v(1)?)?;sx=x;sy=y;}},
            77=>{x=v(0)?;y=v(1)?;if k>0{path.line_to(v(0)?,v(1)?)?;}
                else{path.move_to(v(0)?,v(1)?)?;sx=x;sy=y;}},
            108=>{path.r_line_to(v(0)?,v(1)?)?;x+=v(0)?;y+=v(1)?;},
            76=>{path.line_to(v(0)?,v(1)?)?;x=v(0)?;y=v(1)?;},
            104=>{path.r_line_to(v(0)?,0.0)?;x+=v(0)?;},
            72=>{path.line_to(v(0)?,y)?;x=v(0)?;},
            118=>{path.r_line_to(0.0,v(0)?)?;y+=v(0)?;},
            86=>{path.line_to(x,v(0)?)?;y=v(0)?;},
            99=>{path.r_cubic_to(v(0)?,v(1)?,v(2)?,v(3)?,v(4)?,v(5)?)?;
                cx=x+v(2)?;cy=y+v(3)?;x+=v(4)?;y+=v(5)?;},
            67=>{path.cubic_to(v(0)?,v(1)?,v(2)?,v(3)?,v(4)?,v(5)?)?;
                x=v(4)?;y=v(5)?;cx=v(2)?;cy=v(3)?;},
            115=>{let (rx,ry)=if matches!(previous,99|115|67|83){(x-cx,y-cy)}else{(0.0,0.0)};
                path.r_cubic_to(rx,ry,v(0)?,v(1)?,v(2)?,v(3)?)?;
                cx=x+v(0)?;cy=y+v(1)?;x+=v(2)?;y+=v(3)?;},
            83=>{let (rx,ry)=if matches!(previous,99|115|67|83){(2.0*x-cx,2.0*y-cy)}else{(x,y)};
                path.cubic_to(rx,ry,v(0)?,v(1)?,v(2)?,v(3)?)?;
                cx=v(0)?;cy=v(1)?;x=v(2)?;y=v(3)?;},
            113=>{path.r_quad_to(v(0)?,v(1)?,v(2)?,v(3)?)?;
                cx=x+v(0)?;cy=y+v(1)?;x+=v(2)?;y+=v(3)?;},
            81=>{path.quad_to(v(0)?,v(1)?,v(2)?,v(3)?)?;
                cx=v(0)?;cy=v(1)?;x=v(2)?;y=v(3)?;},
            116=>{let (rx,ry)=if matches!(previous,113|116|81|84){(x-cx,y-cy)}else{(0.0,0.0)};
                path.r_quad_to(rx,ry,v(0)?,v(1)?)?;cx=x+rx;cy=y+ry;x+=v(0)?;y+=v(1)?;},
            84=>{let (rx,ry)=if matches!(previous,113|116|81|84){(2.0*x-cx,2.0*y-cy)}else{(x,y)};
                path.quad_to(rx,ry,v(0)?,v(1)?)?;cx=rx;cy=ry;x=v(0)?;y=v(1)?;},
            97=>{unsafe { draw_arc(path,x,y,v(5)?+x,v(6)?+y,v(0)?,v(1)?,v(2)?,v(3)?!=0.0,v(4)?!=0.0) }?;
                x+=v(5)?;y+=v(6)?;cx=x;cy=y;},
            65=>{unsafe { draw_arc(path,x,y,v(5)?,v(6)?,v(0)?,v(1)?,v(2)?,v(3)?!=0.0,v(4)?!=0.0) }?;
                x=v(5)?;y=v(6)?;cx=x;cy=y;},
            _=>{},
        }
        previous=command;k+=increment;
    }
    *current=[x,y,cx,cy,sx,sy];Ok(())
}
#[allow(clippy::too_many_arguments)]
unsafe fn draw_arc(path:&Path,x0:f32,y0:f32,x1:f32,y1:f32,a:f32,b:f32,theta:f32,
    more_than_half:bool,positive:bool)->Result<(),CallbackFailure>{
    let angle=math::to_radians(theta as f64);let cos=math::cos(angle);let sin=math::sin(angle);
    let x0p=(x0 as f64*cos+y0 as f64*sin)/a as f64;
    let y0p=(-(x0 as f64)*sin+y0 as f64*cos)/b as f64;
    let x1p=(x1 as f64*cos+y1 as f64*sin)/a as f64;
    let y1p=(-(x1 as f64)*sin+y1 as f64*cos)/b as f64;
    let dx=x0p-x1p;let dy=y0p-y1p;let xm=(x0p+x1p)/2.0;let ym=(y0p+y1p)/2.0;
    let dsq=dx*dx+dy*dy;
    if dsq==0.0{native_log_output::warning(native_log_output::MAIN,"PathParser"," Points are coincident");return Ok(());}
    let disc=1.0/dsq-1.0/4.0;
    if disc<0.0{
        native_log_output::warning(native_log_output::MAIN,"PathParser",&format!("Points are too far apart {}",
            native_float_sdk::to_string_double(dsq)));
        let adjust=(math::sqrt(dsq)/1.99999) as f32;
        return unsafe { draw_arc(path,x0,y0,x1,y1,a*adjust,b*adjust,theta,more_than_half,positive) };
    }
    let s=math::sqrt(disc);let sdx=s*dx;let sdy=s*dy;
    let (mut cx,mut cy)=if more_than_half==positive{(xm-sdy,ym+sdx)}else{(xm+sdy,ym-sdx)};
    let eta0=math::atan2(y0p-cy,x0p-cx);let eta1=math::atan2(y1p-cy,x1p-cx);
    let mut sweep=eta1-eta0;
    if positive!=(sweep>=0.0){if sweep>0.0{sweep-=2.0*std::f64::consts::PI;}else{sweep+=2.0*std::f64::consts::PI;}}
    cx*=a as f64;cy*=b as f64;let tcx=cx;cx=cx*cos-cy*sin;cy=tcx*sin+cy*cos;
    arc_to_bezier(path,cx,cy,a as f64,b as f64,x0 as f64,y0 as f64,angle,eta0,sweep)
}
#[allow(clippy::too_many_arguments)]
fn arc_to_bezier(path:&Path,cx:f64,cy:f64,a:f64,b:f64,mut e1x:f64,mut e1y:f64,
    theta:f64,start:f64,sweep:f64)->Result<(),CallbackFailure>{
    let count=math::ceil(math::abs_double(sweep*4.0/std::f64::consts::PI)) as i32;
    let mut eta1=start;let cos=math::cos(theta);let sin=math::sin(theta);
    let cos_eta1=math::cos(eta1);let sin_eta1=math::sin(eta1);
    let mut ep1x=(-a*cos*sin_eta1)-(b*sin*cos_eta1);
    let mut ep1y=(-a*sin*sin_eta1)+(b*cos*cos_eta1);
    let per_segment=sweep/count as f64;
    for _ in 0..count{
        let eta2=eta1+per_segment;let sin_eta2=math::sin(eta2);let cos_eta2=math::cos(eta2);
        let e2x=cx+(a*cos*cos_eta2)-(b*sin*sin_eta2);
        let e2y=cy+(a*sin*cos_eta2)+(b*cos*sin_eta2);
        let ep2x=-a*cos*sin_eta2-b*sin*cos_eta2;
        let ep2y=-a*sin*sin_eta2+b*cos*cos_eta2;
        let tan_diff2=math::tan((eta2-eta1)/2.0);
        let alpha=math::sin(eta2-eta1)*(math::sqrt(4.0+(3.0*tan_diff2*tan_diff2))-1.0)/3.0;
        let q1x=e1x+alpha*ep1x;let q1y=e1y+alpha*ep1y;
        let q2x=e2x-alpha*ep2x;let q2y=e2y-alpha*ep2y;
        path.r_line_to(0.0,0.0)?;
        path.cubic_to(q1x as f32,q1y as f32,q2x as f32,q2y as f32,e2x as f32,e2y as f32)?;
        eta1=eta2;e1x=e2x;e1y=e2y;ep1x=ep2x;ep1y=ep2y;
    }
    Ok(())
}
