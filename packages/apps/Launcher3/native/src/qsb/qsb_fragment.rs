// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original QsbContainerView.QsbFragment on its SAME Framework Fragment.
//! Only inward fields live here; each real API/callback independently roots
//! the Fragment, Activity, child View and image through release RETURN.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::qsb_container_view::QsbContainerView;
use native_activity_client::ActivitySource;
use native_application_abi::Reference;
use native_appwidget_host_client::{AppWidgetHostCallbacks, AppWidgetHostMember};
use native_fragment_client::{Fragment, FragmentCallbacks, FragmentOverrides, FragmentSource};
use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext, MainLocalBinding, ViewMember, ViewResult};
use std::{cell::RefCell,rc::Rc,sync::Arc};
type Result<T>=std::result::Result<T,CallbackFailure>;
#[derive(Default)]
struct Bindings{activity:Option<ActivitySource>,wrapper:Option<ViewMember>}
pub struct QsbFragment{
    bindings:RefCell<Bindings>,
    source:once_cell::unsync::OnceCell<FragmentSource>,
    local: once_cell::unsync::OnceCell<MainLocalBinding<Self>>,
    host:RefCell<Option<AppWidgetHostMember>>,
    widget_info:RefCell<Option<native_context_sdk::AppWidgetProviderInfo>>,
    orientation:std::cell::Cell<i32>,
}
impl QsbFragment{
    pub const NAME:&'static str="com.android.launcher3.qsb.QsbContainerView$QsbFragment";
    /// Original Fragment() and its one declaring subclass allocation.
    pub fn construct()->Result<Reference>{
        let value=Rc::new(Self{bindings:RefCell::new(Bindings::default()),
            source:once_cell::unsync::OnceCell::new(),host:RefCell::new(None),
            local: once_cell::unsync::OnceCell::new(),
            widget_info:RefCell::new(None),orientation:std::cell::Cell::new(0)});
        let fields = crate::image::class_fields()?.main_value_factory().create_typed(value.clone())?;
        value.local.set(fields.weak_binding()).unwrap_or_else(|_| unreachable!("one declaring field allocation"));
        let (fragment, source) = Fragment::new::<_, Self>(&Self::NAME.to_utf16_vec(), fields)?;
        value.source.set(source).unwrap_or_else(|_|unreachable!("one original Fragment allocation"));
        Ok(fragment.as_reference().clone())
    }
    fn source(&self)->&FragmentSource{self.source.get().expect("constructor publishes source before callbacks")}
    
    fn context(fragment:&Fragment)->Result<ConstructorContext>{
        fragment.context()?.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Same actual Fragment.mHost Activity backedge. Do not preserve an outward
    /// ConstructorContext in the subclass and close Activity->Fragment->Activity.
    fn bind_activity(&self,context:&ConstructorContext)->Result<()>{
        let mut current=context.clone();
        let activity=loop{
            let metadata=current.declaring_class()?;
            if let Some(component) = metadata.component { break ActivitySource::from_context_component(component); }
            if !metadata.is_wrapper{return Err(boundary("QsbFragment actual attached Activity source"));}
            current=current.base_context()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        };
        let previous=self.bindings.borrow_mut().activity.replace(activity);
        drop(previous);Ok(())
    }
    fn bind_wrapper(&self,wrapper:ViewMember)->Result<()>{
        let previous=self.bindings.borrow_mut().wrapper.replace(wrapper);
        drop(previous);Ok(())
    }
    fn on_init(&self,fragment:&Fragment)->Result<()>{
        // FragmentWithPreview.onCreate calls super first. Its preview Context
        // is genuinely null on this normal cold path, not an Application alias.
        let context=Self::context(fragment)?;
        self.bind_activity(&context)?;
        // A method reference owns the SAME Fragment; its physical inward weak
        // capture is restored by the Host's Fragment source before any borrow.
        let local = self.local.get().expect("constructor publishes the declaring fields").clone();
        let hooks=Arc::new(HostHooks{local,source:self.source().clone()});
        let host = AppWidgetHostMember::new(&context, 1026, None, hooks)?;
        let old=self.host.replace(Some(host));drop(old);
        // Original second getContext, after createHost and field assignment.
        let context=Self::context(fragment)?;
        self.orientation.set(context.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .configuration()?.orientation());
        Ok(())
    }
    fn create_view(&self,fragment:&Fragment)->Result<ViewResult>{
        let context=Self::context(fragment)?;
        let wrapper = native_frame_layout_client::FrameLayout::new_context(&context)?;
        self.bind_wrapper(wrapper.member().clone())?;
        if crate::config::feature_flags::QSB_ON_FIRST_SCREEN{
            if defer_widget_embedding_for_core_diagnostic()?{
                native_log_output::warning(native_log_output::MAIN,"QsbFragment",
                    "Core diagnostic: deferring QSB widget embedding and listening; provider binding/HostView remain incomplete");
            }else{
                let host=self.host.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                host.rooted()?.start_listening()?;
                let child=self.create_qsb(fragment,wrapper.view())?;
                wrapper.view().add_view_default(Some(child.view()))?;
            }
        }
        Ok(wrapper)
    }
    fn create_qsb(&self,fragment:&Fragment,parent:&native_view_client::View)->Result<ViewResult>{
        let context=Self::context(fragment)?;
        let info=QsbContainerView::search_widget_provider_info(&context)?;
        let present=info.is_some();let previous=self.widget_info.replace(info);drop(previous);
        if !present{return default_view(parent);}
        // A real provider is NOT a legal null fallback. Options/ID allocation,
        // binding and HostView inflation need their real original consumers.
        Err(boundary("QsbFragment non-null provider bind options and HostView"))
    }
    fn rebind(&self)->Result<()>{
        if !crate::config::feature_flags::QSB_ON_FIRST_SCREEN{return Ok(());}
        if defer_widget_embedding_for_core_diagnostic()?{
            native_log_output::warning(native_log_output::MAIN,"QsbFragment",
                "Core diagnostic: deferring QSB widget rebind; provider binding/HostView remain incomplete");
            return Ok(());
        }
        let wrapper=self.bindings.borrow().wrapper.clone();
        if let Some(wrapper)=wrapper{
            let fragment=self.source().rooted()?;
            if fragment.context()?.is_some(){
                let wrapper=wrapper.rooted()?;
                wrapper.view().remove_all_views()?;
                let child=self.create_qsb(&fragment,wrapper.view())?;
                wrapper.view().add_view_default(Some(child.view()))?;
            }
        }Ok(())
    }
}
// This existing boot profile is a recovery diagnostic, not a substitute for
// QSB provider discovery or successful binding. Keep the real Fragment/Host/
// wrapper and their lifecycle; only this optional consumer is deferred. The
// Workspace's independent LauncherWidgetHolder is never consulted or changed.
fn defer_widget_embedding_for_core_diagnostic()->Result<bool>{
    Ok(native_system_properties_read_sdk::get_boolean("ro.boot.native_core_diagnostic",false)?
        ||native_system_properties_read_sdk::get_boolean("ro.boot.native_core_diagnostic_ams_ready",false)?)
}
fn default_view(parent:&native_view_client::View)->Result<ViewResult>{
    let context=parent.context()?;
    let inflater=native_layout_inflater_client::LayoutInflater::from_context(&context)?;
    let result=inflater.inflate_with_attach(crate::r::QSB_DEFAULT_VIEW,Some(parent),false)?;
    let search=result.view().find_view_by_id(crate::r::BTN_QSB_SEARCH as i32)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let listener = native_view_client::ClickListener::new(Rc::new(SearchClick));
    search.view().set_click_listener(Some(&listener))?;
    Ok(result)
}
impl FragmentOverrides<QsbFragment> for QsbFragment {
    const CALLBACKS: FragmentCallbacks<Self> = FragmentCallbacks {
        on_create: Some(|fields, fragment, _saved| {
            fragment.super_on_create()?;
            fields.on_init(fragment)
        }),
        on_resume: Some(|_, fragment, _saved| fragment.super_on_resume()),
        on_destroy: Some(|fields, fragment, _saved| {
            let host = fields.host.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            host.rooted()?.stop_listening()?;
            fragment.super_on_destroy()
        }),
        on_create_view: Some(|fields, fragment, _inflater, _container, _saved| {
            fields.create_view(fragment).map(Some)
        }),
        ..FragmentCallbacks::INHERITED
    };
}

struct HostHooks {
    local: MainLocalBinding<QsbFragment>,
    source: FragmentSource,
}

impl AppWidgetHostCallbacks for HostHooks {
    fn rooted_source(&self) -> Result<native_application_abi::SharedReference> {
        self.source.rooted_shared()
    }

    fn on_providers_changed(&self) -> Result<()> {
        let _fragment = self.source.rooted()?;
        self.local.with(QsbFragment::rebind)
    }
}

struct SearchClick;

impl native_view_client::ClickAction for SearchClick {
    fn click(&self, _view: &native_view_client::ScopedViewResult<'_>) -> Result<()> {
        Err(boundary("Launcher.startSearch click is outside cold QSB construction"))
    }
}
fn boundary(message:&'static str)->CallbackFailure{CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,message))}
