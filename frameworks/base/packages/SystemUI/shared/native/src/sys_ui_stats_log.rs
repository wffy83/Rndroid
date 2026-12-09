// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected generated SysUiStatsLog snapshot overloads. The actual StatsEvent
//! builder/encoder/socket/pool remain in the original shared StatsD Framework.
use native_handler_runtime::CallbackFailure;
use native_stats_event_sdk::{Builder,StatsEvent};

/// Generated LauncherUIChanged overload, in schema field order. This shares
/// the original StatsEvent builder/UTF-8 encoder and pooled StatsLog transport.
#[allow(clippy::too_many_arguments)]
pub fn write_launcher_event(action:i32,src:i32,dst:i32,extension:&[u8],swipe:bool,event:i32,
    item:i32,instance:i32,uid:i32,package:Option<&[u16]>,component:Option<&[u16]>,
    x:i32,y:i32,page:i32,parent_x:i32,parent_y:i32,parent_page:i32,hierarchy:i32,work:bool,
    rank:i32,from_state:i32,to_state:i32,text:Option<&[u16]>,cardinality:i32,features:i32,
    search:i32,attributes:&[u8],input_type:i32)->Result<(),CallbackFailure>{
    let mut builder=Builder::new();builder.set_atom_id(19).write_int(action).write_int(src).write_int(dst)
        .write_byte_array(extension).write_boolean(swipe).write_int(event).write_int(item)
        .write_int(instance).write_int(uid).add_bool_annotation(1,true);
    string(&mut builder,package)?;string(&mut builder,component)?;
    builder.write_int(x).write_int(y).write_int(page).write_int(parent_x).write_int(parent_y)
        .write_int(parent_page).write_int(hierarchy).write_boolean(work).write_int(rank)
        .write_int(from_state).write_int(to_state);
    string(&mut builder,text)?;
    builder.write_int(cardinality).write_int(features).write_int(search).write_byte_array(attributes)
        .write_int(input_type).use_pooled_buffer();
    native_stats_event_sdk::write(builder.build());Ok(())
}

fn string(builder:&mut Builder,value:Option<&[u16]>)->Result<(),CallbackFailure>{
    let bytes=value.map(native_string_factory_sdk::utf8_bytes).transpose()?;
    let text=bytes.as_ref().map(|bytes|std::str::from_utf8(bytes).expect("original UTF-8 encoder result"));
    builder.write_string(text);Ok(())
}
#[allow(clippy::too_many_arguments)]
fn common(code:i32,event:i32,item:i32,instance:i32,uid:i32,package:Option<&[u16]>,component:Option<&[u16]>,
    x:i32,y:i32,page:i32,parent_x:i32,parent_y:i32,parent_page:i32,hierarchy:i32,work:bool,
    origin:i32,cardinality:i32,span_x:i32,span_y:i32)->Result<Builder,CallbackFailure>{
    let mut builder=Builder::new();builder.set_atom_id(code).write_int(event).write_int(item)
        .write_int(instance).write_int(uid).add_bool_annotation(1,true);
    string(&mut builder,package)?;string(&mut builder,component)?;
    builder.write_int(x).write_int(y).write_int(page).write_int(parent_x).write_int(parent_y)
        .write_int(parent_page).write_int(hierarchy).write_boolean(work).write_int(origin)
        .write_int(cardinality).write_int(span_x).write_int(span_y);
    Ok(builder)
}
/// Original generated write(LAUNCHER_SNAPSHOT,...), pooled only for this pushed atom.
#[allow(clippy::too_many_arguments)]
pub fn write_launcher_snapshot(event:i32,item:i32,instance:i32,uid:i32,package:Option<&[u16]>,component:Option<&[u16]>,
    x:i32,y:i32,page:i32,parent_x:i32,parent_y:i32,parent_page:i32,hierarchy:i32,work:bool,
    origin:i32,cardinality:i32,span_x:i32,span_y:i32,features:i32,attributes:&[u8])->Result<(),CallbackFailure>{
    let mut builder=common(262,event,item,instance,uid,package,component,x,y,page,parent_x,parent_y,
        parent_page,hierarchy,work,origin,cardinality,span_x,span_y)?;
    builder.write_int(features).write_byte_array(attributes).use_pooled_buffer();
    native_stats_event_sdk::write(builder.build());Ok(())
}
/// Original generated buildStatsEvent(LAUNCHER_LAYOUT_SNAPSHOT,...); no pooled
/// buffer request is made for this pulled event.
#[allow(clippy::too_many_arguments)]
pub fn build_launcher_layout_snapshot(event:i32,item:i32,instance:i32,uid:i32,package:Option<&[u16]>,component:Option<&[u16]>,
    x:i32,y:i32,page:i32,parent_x:i32,parent_y:i32,parent_page:i32,hierarchy:i32,work:bool,
    origin:i32,cardinality:i32,span_x:i32,span_y:i32,attributes:&[u8],kids:bool)->Result<StatsEvent,CallbackFailure>{
    let mut builder=common(10108,event,item,instance,uid,package,component,x,y,page,parent_x,parent_y,
        parent_page,hierarchy,work,origin,cardinality,span_x,span_y)?;
    builder.write_byte_array(attributes).write_boolean(kids);Ok(builder.build())
}
