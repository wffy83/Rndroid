// Copyright (C) 2023 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original WallpaperDataParser: retained records are changed in place under
//! the caller's WMS monitor; representation mutexes do not cross foreign calls.


#[cfg(target_os = "android")]
use native_framework::native_core_oj::native_file_input_stream as file_stream;
#[cfg(not(target_os = "android"))]
use native_file_input_stream_client as file_stream;
#[cfg(native_services_image)]
use native_framework::native_core_oj::native_file_output_stream as file_output;
#[cfg(not(native_services_image))]
use native_file_output_stream_client as file_output;
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::wallpaper::data::{self, WallpaperData,WallpaperRecord,SYSTEM,LOCK};
use crate::wallpaper::display_helper::{WallpaperDisplayHelper,null_pointer};
use native_framework::{native_context_impl::NativeApplicationContext,native_intent::Utf16ComponentName,
    native_rect::Rect,native_xml as xml};
use native_file_path_client::FilePath;
use file_stream::FileInputStream;
use file_output::FileOutputStream;
use native_handler_runtime::CallbackFailure;
use native_framework::native_journaled_file::JournaledFile;
use native_framework::native_wallpaper_colors::{WallpaperColors,ColorPopulations};
use std::{collections::BTreeMap,sync::{Arc,Mutex},io};

// The original separately owned cropper is invoked only by its actual source/
// missing-crop branch. Its real implementation is supplied by the service.
pub(super) trait WallpaperCropper:Send+Sync {
    fn generate_crop(&self,wallpaper:&WallpaperRecord)->Result<(),CallbackFailure>;
}
pub(super) struct LoadingResult {
    pub system:Option<WallpaperRecord>,pub lock:Option<WallpaperRecord>,pub success:bool,
}
pub(super) struct WallpaperDataParser {
    display:Arc<WallpaperDisplayHelper>,cropper:Arc<dyn WallpaperCropper>,
    image:Option<Utf16ComponentName>,separate:bool,
}
fn file_input_failure(error:file_stream::Error)->CallbackFailure {
    match error.into_uncaught() {
        Ok(original)=>unsafe { CallbackFailure::from_uncaught(original) },
        Err(error)=>CallbackFailure::new(error),
    }
}
fn file_output_failure(error:file_output::Error)->CallbackFailure {
    match error.into_uncaught() {
        Ok(original)=>unsafe { CallbackFailure::from_uncaught(original) },
        Err(error)=>CallbackFailure::new(error),
    }
}
fn xml_failure(error:io::Error)->CallbackFailure {
    match xml::into_uncaught(error) {
        Ok(original)=>unsafe { CallbackFailure::from_uncaught(original) },
        Err(error)=>CallbackFailure::new(error),
    }
}
fn log(priority:i32,message:&[u16])->Result<(),CallbackFailure> {
    let tag="WallpaperDataParser".to_utf16_vec();
    if priority==5 { native_framework::native_log_output::warning_nullable(
        native_framework::native_log_output::SYSTEM,Some(&tag),Some(message))?; }
    else { native_framework::native_log_output::info_nullable(
        native_framework::native_log_output::SYSTEM,Some(&tag),Some(message))?; }
    Ok(())
}
struct ParseFailure { original:CallbackFailure,caught:bool,not_found:bool }
impl From<CallbackFailure> for ParseFailure {
    fn from(original:CallbackFailure)->Self {
        use native_throwable_text_abi::CatchMembership as C;
        let caught=[C::NullPointer,C::NumberFormat,C::XmlPullParser,C::IOException,C::IndexOutOfBounds]
            .iter().any(|kind|native_throwable_sdk::has_catch_membership(&original,*kind));
        Self { original,caught,not_found:false }
    }
}
fn parsed(error:io::Error)->ParseFailure {
    // Preserve the parser's producing branch, including its actual IOException
    // root, not the Rust ErrorKind used to transport it.
    let caught=xml::file_exception(&error).is_some();
    let mut failure=ParseFailure::from(xml_failure(error));
    failure.caught|=caught;failure
}
impl WallpaperDataParser {
    pub fn new(context:&NativeApplicationContext,display:Arc<WallpaperDisplayHelper>,
        cropper:Arc<dyn WallpaperCropper>)->Result<Self,CallbackFailure> {
        let resources=context.context_resources().map_err(|e|e.into_callback_failure())?
            .ok_or_else(null_pointer)?;
        let image=resources.text(0x01040450).map_err(|e|e.into_callback_failure())?;
        let image=Utf16ComponentName::unflatten_utf16(&image);
        let separate=native_framework::native_system_properties::get_boolean(
            "persist.wm.debug.lockscreen_live_wallpaper",false).map_err(CallbackFailure::new)?;
        Ok(Self { display,cropper,image,separate })
    }
    fn journal(&self,user:i32)->Result<JournaledFile,CallbackFailure> {
        let file=data::child(&data::directory(user)?,data::INFO)?
            .absolute_file().map_err(data::path_failure)?;
        let mut temporary=file.as_utf16().to_vec();temporary.extend(".tmp".encode_utf16());
        // Preserve the already-issued canonical File allocation at this platform
        // call boundary; JournaledFile and its returned alias call Core directly.
        let file=unsafe { native_core_oj::native_file_sdk_owner::original_file(file.as_reference()) }
            .expect("Wallpaper canonical File constructor");
        let temporary=native_core_oj::native_file_path_owner::FilePath::new(Some(&temporary))
            .map_err(|error|CallbackFailure::new(error))?;
        Ok(JournaledFile::new(Some(file),Some(Arc::new(temporary))))
    }
    pub fn load(&self,user:i32,keep_dimensions:bool,mut system:Option<WallpaperRecord>,
        mut lock:Option<WallpaperRecord>,which:i32)->Result<LoadingResult,CallbackFailure> {
        let journal=self.journal(user)?;
        let file=journal.choose_for_read()?;
        let migrate=system.is_none();
        let load_system=!self.separate||which&SYSTEM!=0;
        let load_lock=!self.separate||which&LOCK!=0;
        if self.separate { system=None;lock=None; }
        if system.is_none()&&load_system {
            if migrate { self.migrate_from_old()?; }
            let mut wallpaper=WallpaperData::new(user,SYSTEM)?;
            wallpaper.allow_backup=true;
            let wallpaper=Arc::new(Mutex::new(wallpaper));
            let (crop,source)={ let data=wallpaper.lock().unwrap();(data.crop.clone(),data.source.clone()) };
            if !crop.exists().map_err(data::query_failure)? {
                if source.exists().map_err(data::query_failure)? { self.cropper.generate_crop(&wallpaper)?; }
                else { log(4,&"No static wallpaper imagery; defaults will be shown".to_utf16_vec())?; }
            }
            system=Some(wallpaper);
        }
        let display=self.display.get_or_create(0)?;
        let mut stream=None;
        let result=(||->Result<(),ParseFailure> {
            stream=Some(FileInputStream::open(file.as_utf16()).map_err(|error| {
                let not_found=error.is_file_not_found();let io=error.is_io();
                let mut failure=ParseFailure::from(file_input_failure(error));
                // The try's five original classes apply to construction too,
                // including a policy/runtime Throwable returned by open. This
                // stream owner's positive I/O fact is not a Rust ErrorKind.
                failure.caught|=io;failure.not_found=not_found;failure
            })?);
            let mut parser=xml::ResolvedReader::resolve_pull_parser(stream.as_ref().unwrap())
                .map_err(parsed)?.with_utf16_attributes();
            loop {
                match parser.next_event().map_err(parsed)? {
                    xml::Event::Start(element)=> {
                        let system_tag=element.name=="wp";
                        let lock_tag=element.name=="kwp";
                        if (system_tag&&load_system)||(lock_tag&&self.separate&&load_lock) {
                            if lock_tag&&lock.is_none() { lock=Some(Arc::new(Mutex::new(WallpaperData::new(user,LOCK)?))); }
                            let wallpaper=if system_tag { &system } else { &lock };
                            let wallpaper=wallpaper.as_ref().ok_or_else(null_pointer)?;
                            self.parse_attributes(&element,wallpaper,keep_dimensions)?;
                            let component=element.utf16("component").as_deref()
                                .and_then(Utf16ComponentName::unflatten_utf16);
                            let component=component.filter(|value|value.package_utf16()!=
                                "android".to_utf16_vec());
                            wallpaper.lock().unwrap().next_component=component.or_else(||self.image.clone());
                        } else if lock_tag&&!self.separate {
                            if lock.is_none() { lock=Some(Arc::new(Mutex::new(WallpaperData::new(user,LOCK)?))); }
                            self.parse_attributes(&element,lock.as_ref().unwrap(),false)?;
                        }
                    },
                    xml::Event::EndDocument=>return Ok(()),_=>{},
                }
            }
        })();
        let success=match result {
            Ok(())=>true,
            Err(failure) if failure.caught=> {
                if failure.not_found { log(5,&"no current wallpaper -- first boot?".to_utf16_vec())?; }
                else {
                    let mut message="failed parsing ".to_utf16_vec();
                    message.extend_from_slice(file.as_utf16());message.push(32);
                    message.extend(native_throwable_sdk::callback_failure_to_string(&failure.original)?);
                    log(5,&message)?;
                }
                false
            },
            Err(failure)=>return Err(failure.original),
        };
        // Original closeQuietly lies after the catches, not a finally around
        // unchecked escaping parser/log errors. Only close's IOException is ignored.
        if let Some(stream)=&stream { if let Err(error)=stream.close() {
            if !error.is_io() { return Err(file_input_failure(error)); }
        } }
        self.display.ensure_sane(&display,0)?;
        if load_system {
            let wallpaper=system.as_ref().ok_or_else(null_pointer)?;
            if !success {
                wallpaper.lock().unwrap().crop_hint=Rect::default();
                let padding=display.lock().unwrap().padding.clone();
                *padding.lock().unwrap()=Rect::default();
                wallpaper.lock().unwrap().name=Some(Vec::new());
            } else if wallpaper.lock().unwrap().id<=0 { wallpaper.lock().unwrap().id=data::make_id(); }
            let mut data=wallpaper.lock().unwrap();data.ensure_sane();
            data.which=if lock.is_some() { SYSTEM } else { SYSTEM|LOCK };
        }
        if load_lock {
            if !success { lock=None; }
            if let Some(wallpaper)=&lock { let mut data=wallpaper.lock().unwrap();data.ensure_sane();data.which=LOCK; }
        }
        Ok(LoadingResult { system,lock,success })
    }
    fn parse_attributes(&self,element:&xml::Element,wallpaper:&WallpaperRecord,keep:bool)
        ->Result<(),ParseFailure> {
        let id=element.integer("id",-1);
        if id!=-1 {
            wallpaper.lock().unwrap().id=id;
            if id>data::current_id() { data::set_current_id(id); }
        } else { wallpaper.lock().unwrap().id=data::make_id(); }
        let display=self.display.get_or_create(0)?;
        if !keep {
            let width=element.strict_integer_exception("width").map_err(parsed)?;
            display.lock().unwrap().width=width;
            let height=element.strict_integer_exception("height").map_err(parsed)?;
            display.lock().unwrap().height=height;
        }
        for (attribute,set) in [("cropLeft",0),("cropTop",1),("cropRight",2),("cropBottom",3)] {
            let value=element.integer(attribute,0);let mut data=wallpaper.lock().unwrap();
            match set {0=>data.crop_hint.left=value,1=>data.crop_hint.top=value,
                2=>data.crop_hint.right=value,_=>data.crop_hint.bottom=value}
        }
        for (attribute,set) in [("paddingLeft",0),("paddingTop",1),("paddingRight",2),("paddingBottom",3)] {
            let value=element.integer(attribute,0);let padding=display.lock().unwrap().padding.clone();
            let mut padding=padding.lock().unwrap();
            match set {0=>padding.left=value,1=>padding.top=value,
                2=>padding.right=value,_=>padding.bottom=value}
        }
        wallpaper.lock().unwrap().dim_amount=element.float("dimAmount",0.0);
        let dims=element.integer("dimAmountsCount",0);
        if dims>0 {
            let mut values=BTreeMap::new();
            for index in 0..dims { values.insert(element.integer(&format!("dimUID{index}"),0),
                element.float(&format!("dimValue{index}"),0.0)); }
            wallpaper.lock().unwrap().uid_to_dim=values;
        }
        let colors=element.integer("colorsCount",0);
        let all=element.integer("allColorsCount",0);
        if all>0 {
            let mut values=ColorPopulations::with_capacity(all as usize);
            for index in 0..all { values.put(element.integer(&format!("allColorsValue{index}"),0),
                element.integer(&format!("allColorsPopulation{index}"),0))?; }
            let colors=WallpaperColors::from_populations(Arc::new(values),element.integer("colorHints",0))?;
            wallpaper.lock().unwrap().colors=Some(colors);
        } else if colors>0 {
            let mut primary=[None;3];
            for index in 0..colors {
                let color=element.integer(&format!("colorValue{index}"),0);
                if index>2 { break; }primary[index as usize]=Some(color);
            }
            let colors=WallpaperColors::from_primary(primary[0],primary[1],primary[2],element.integer("colorHints",0))?;
            wallpaper.lock().unwrap().colors=Some(colors);
        }
        wallpaper.lock().unwrap().name=element.utf16("name");
        wallpaper.lock().unwrap().allow_backup=element.boolean("backup",false);
        Ok(())
    }
    fn migrate_from_old(&self)->Result<(),CallbackFailure> {
        let directory=data::directory(0)?;
        let crop=data::child(&directory,data::CROP)?;
        let source=data::child(&directory,data::SOURCE)?;
        let original=FilePath::new(Some(&"/data/data/com.android.settings/files/wallpaper".to_utf16_vec()))
            .map_err(data::path_failure)?;
        if crop.exists().map_err(data::query_failure)? {
            if !source.exists().map_err(data::query_failure)? {
                let _ = native_framework::native_file_utils::copy_file_deprecated(&crop, &source)?;
            }
        } else if original.exists().map_err(data::query_failure)? {
            let old_info=FilePath::new(Some(&"/data/system/wallpaper_info.xml".to_utf16_vec()))
                .map_err(data::path_failure)?;
            if old_info.exists().map_err(data::query_failure)? {
                let _=old_info.rename_to(&data::child(&directory,data::INFO)?).map_err(data::query_failure)?;
            }
            let _ = native_framework::native_file_utils::copy_file_deprecated(&original, &crop)?;
            let _ = original.rename_to(&source).map_err(data::query_failure)?;
        }
        Ok(())
    }
    pub fn save(&self,user:i32,system:Option<&WallpaperRecord>,lock:Option<&WallpaperRecord>)
        ->Result<(),CallbackFailure> {
        let mut journal=self.journal(user)?;
        let mut stream=None;
        let result=(||->Result<(),SaveFailure> {
            let selected=journal.choose_for_write().map_err(|original|SaveFailure{original,io:false})?;
            stream=Some(FileOutputStream::open(selected.as_utf16(),false).map_err(SaveFailure::stream)?);
            let mut output=Output(stream.as_ref().unwrap());
            let mut serializer=xml::serializer::ResolvedSerializer::new(&mut output).map_err(SaveFailure::serializer)?;
            serializer.start_document().map_err(SaveFailure::serializer)?;
            if let Some(system)=system { self.write_attributes(&mut serializer,"wp",system)?; }
            if let Some(lock)=lock { self.write_attributes(&mut serializer,"kwp",lock)?; }
            serializer.end_document().map_err(SaveFailure::serializer)?;
            drop(serializer);
            // FileOutputStream inherits OutputStream.flush's no-op here.
            let _=stream.as_ref().unwrap().sync();
            stream.as_ref().unwrap().close().map_err(SaveFailure::stream)?;
            journal.commit().map_err(|original|SaveFailure{original,io:false})?;
            Ok(())
        })();
        match result {
            Ok(())=>Ok(()),Err(failure) if failure.io=> {
                if let Some(stream)=&stream { if let Err(error)=stream.close() {
                    if !error.is_io() { return Err(file_output_failure(error)); }
                } }
                journal.rollback()
            },Err(failure)=>Err(failure.original),
        }
    }
    fn write_attributes(&self,out:&mut xml::serializer::ResolvedSerializer<'_>,tag:&str,data:&WallpaperRecord)
        ->Result<(),SaveFailure> {
        let display=self.display.get_or_create(0).map_err(|original|SaveFailure{original,io:false})?;
        // Original service mLock excludes all data mutation during this writer.
        // Clone values before foreign serializers; references to colors remain the
        // very original map/object rather than a re-created colors representation.
        let (width,height,padding)={ let display=display.lock().unwrap();(display.width,display.height,display.padding.clone()) };
        let padding=*padding.lock().unwrap();
        let (id,crop,dim,amounts,colors,name,component,backup)={ let data=data.lock().unwrap();
            (data.id,data.crop_hint,data.dim_amount,data.uid_to_dim.clone(),data.colors.clone(),
                data.name.clone(),data.component.clone(),data.allow_backup) };
        let body=(|| {
            out.start_tag(tag)?;
            for (name,value) in [("id",id),("width",width),("height",height),("cropLeft",crop.left),
                ("cropTop",crop.top),("cropRight",crop.right),("cropBottom",crop.bottom)] { out.attribute_int(name,value)?; }
            for (name,value) in [("paddingLeft",padding.left),("paddingTop",padding.top),
                ("paddingRight",padding.right),("paddingBottom",padding.bottom)] {
                if value!=0 { out.attribute_int(name,value)?; }
            }
            out.attribute_float("dimAmount",dim)?;
            out.attribute_int("dimAmountsCount",amounts.len() as i32)?;
            for (index,(uid,value)) in amounts.iter().enumerate() {
                out.attribute_int(&format!("dimUID{index}"),*uid)?;
                out.attribute_float(&format!("dimValue{index}"),*value)?;
            }
            if let Some(colors)=&colors {
                out.attribute_int("colorsCount",colors.main_colors().len() as i32)?;
                for (index,color) in colors.main_colors().iter().enumerate() { out.attribute_int(&format!("colorValue{index}"),*color)?; }
                out.attribute_int("allColorsCount",colors.all_colors().len() as i32)?;
                for (index,(color,population)) in colors.all_colors().entries().enumerate() {
                    out.attribute_int(&format!("allColorsValue{index}"),color)?;
                    out.attribute_int(&format!("allColorsPopulation{index}"),population)?;
                }
                out.attribute_int("colorHints",colors.hints())?;
            }
            out.attribute_optional_utf16("name",name.as_deref())?;
            if let Some(component)=&component { if Some(component)!=self.image.as_ref() {
                out.attribute_utf16("component",&component.flatten_to_short_utf16())?;
            } }
            if backup { out.attribute_boolean("backup",true)?; }
            out.end_tag(tag)
        })();
        body.map_err(SaveFailure::serializer)
    }
}
struct Output<'a>(&'a FileOutputStream);
impl io::Write for Output<'_> {
    fn write(&mut self,bytes:&[u8])->io::Result<usize> { self.0.write(bytes).map_err(|e|e.into_io())?;Ok(bytes.len()) }
    fn flush(&mut self)->io::Result<()> { Ok(()) }
}
struct SaveFailure { original:CallbackFailure,io:bool }
impl SaveFailure {
    fn stream(error:file_output::Error)->Self {
        let io=error.is_io();Self { original:file_output_failure(error),io }
    }
    fn serializer(error:Box<dyn std::error::Error+Send+Sync>)->Self {
        match xml::serializer::original_failure(error) {
            xml::serializer::OriginalFailure::Io(error)=> {
                let io=xml::serializer::is_io_error(&error);Self { original:xml_failure(error),io }
            },
            xml::serializer::OriginalFailure::Throwable{failure,io}=>Self { original:failure,io },
            xml::serializer::OriginalFailure::Native(error)=>Self { original:CallbackFailure::from_boxed(error),io:false },
        }
    }
}
