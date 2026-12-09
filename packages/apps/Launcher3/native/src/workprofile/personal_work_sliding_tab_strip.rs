// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original two-tab LinearLayout. Its real superclass owns measurement/LPs.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{launcher::Launcher,views::declared_view::DeclaredClass};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{XmlParserSdkView,XmlResourceParser};
use native_view_client::{ConstructorContext,View,ViewCallbacks,ViewClass,ViewOverrides,ViewResult,ViewWeak};
use std::{cell::{Cell,RefCell},rc::{Rc,Weak}};
pub trait OnActivePageChangedListener{
    unsafe fn on_active_page_changed(&self,page:i32)->Result<(),CallbackFailure>;
}
pub struct PersonalWorkSlidingTabStrip{
    activity:Weak<Launcher>,view:RefCell<Option<ViewWeak>>,align_on_icon:Cell<bool>,last_active_page:Cell<i32>,
    listener:RefCell<Option<Rc<dyn OnActivePageChangedListener>>>,
}
pub(crate) static CLASS: ViewClass<PersonalWorkSlidingTabStrip> = ViewClass::new();
impl DeclaredClass for PersonalWorkSlidingTabStrip{const NAME:&'static str="com.android.launcher3.workprofile.PersonalWorkSlidingTabStrip";
    const VIEW_CLASS: &'static ViewClass<Self> = &CLASS;
}
impl PersonalWorkSlidingTabStrip{
    pub fn construct(context:&ConstructorContext,attrs:Option<&XmlParserSdkView>,activity:Weak<Launcher>)->Result<ViewResult,CallbackFailure>{
        let fields=Self{activity,view:RefCell::new(None),align_on_icon:Cell::new(false),last_active_page:Cell::new(0),
            listener:RefCell::new(None)};
        let declaration = CLASS.declare::<TabsCallbacks>(fields, Self::NAME).with_overlapping_rendering(false);
        let original = native_linear_layout_client::LinearLayout::new_subclass(context, attrs, &Self::NAME.to_utf16_vec(), declaration)?;
        let fields = CLASS.borrow(&original)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let instance = fields.fields();
        *instance.view.borrow_mut()=Some(original.weak_binding()?);
        let theme=context.theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut parser=attrs.map(|value|XmlResourceParser::from_sdk_view(value.clone()).map_err(|_|crate::boundary("same tab XML parser required"))).transpose()?;
        let mut array=match parser.as_mut(){Some(parser)=>theme.obtain_styled_attributes_xml_classified(parser,&crate::r::PERSONALWORKSLIDINGTABSTRIP,0,0)?,
            None=>theme.obtain_styled_attributes_null_classified(&crate::r::PERSONALWORKSLIDINGTABSTRIP,0,0)?};
        instance.align_on_icon.set(array.get_boolean_classified(crate::r::PERSONALWORKSLIDINGTABSTRIP_ALIGNONICON,false)?);array.recycle_classified()?;
        Ok(original)
    }
    fn original(&self) -> Result<ViewResult, CallbackFailure> {
        let view = self.view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        view.rooted()
    }
    pub unsafe fn set_active_marker(&self,page:i32)->Result<(),CallbackFailure>{
        let original=self.original()?;let count=original.view().child_count()?;
        for index in 0..count{let child=original.view().child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            // Actual XML children are Button instances; the owner issues the
            // superclass fact before this original checkcast/setSelected.
            if !child.is_button(){return Err(native_throwable_sdk::class_cast_message(Some(
                &"View cannot be cast to android.widget.Button".to_utf16_vec())));}
            child.view().set_selected(index==page)?;}
        let listener=self.listener.borrow().clone();if let Some(listener)=listener{if self.last_active_page.get()!=page{unsafe { listener.on_active_page_changed(page) }?;}}
        self.last_active_page.set(page);Ok(())
    }
    pub fn set_on_active_page_changed_listener(&self,value:Option<Rc<dyn OnActivePageChangedListener>>)->Result<(),CallbackFailure>{
        let old=self.listener.replace(value);drop(old);Ok(())
    }
    fn on_measure(&self,view:&View,width:i32,height:i32)->Result<(),CallbackFailure>{
        let width=if self.align_on_icon.get(){let total=width&0x3fff_ffff;let context=view.context()?;
            let launcher=crate::views::activity_context::lookup_launcher(Some(&context),&self.activity)?;let profile=launcher.device_profile()?;
            let columns=profile.num_shown_all_apps_columns;if columns==0{return Err(native_throwable_sdk::arithmetic_message(Some(&"/ by zero".to_utf16_vec())));}
            let icon_padding=total.wrapping_div(columns).wrapping_sub(profile.layout().all_apps_icon_size_px);
            total.wrapping_sub(icon_padding)&0x3fff_ffff|0x4000_0000
        }else{width};native_linear_layout_client::LinearLayout::on_measure_super(view,width,height)
    }
}
struct TabsCallbacks;

impl ViewOverrides<PersonalWorkSlidingTabStrip> for TabsCallbacks {
    const CALLBACKS: ViewCallbacks<PersonalWorkSlidingTabStrip> = ViewCallbacks {
        on_measure: Some(|entry, width, height| entry.fields().on_measure(entry.view(), width, height)),
        ..ViewCallbacks::INHERITED
    };
}
