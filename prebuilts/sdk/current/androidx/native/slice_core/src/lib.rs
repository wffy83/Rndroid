// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original slice-core 1.1.0-alpha02 constructor/attachInfo owner, bundled in its APK.
//! Platform SliceProvider stays in Frame; Settings supplies only its own subclass business.
mod requests;
pub use requests::SliceRequests;
use native_content_provider_client::ContentProvider;
use native_content_provider_image_abi as image;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_slice_provider_client::Permissions;

/// Original abstract AndroidX subclass hook, not a Framework-side Settings business bridge.
pub trait Subclass {
    /// Original final onCreate's virtual subclass hook, after the same base partial commits.
    fn on_create_slice_provider(&mut self, context: &Context,
        code_source: &native_application_abi::Reference) -> Result<bool, CallbackFailure>;
}
/// Original AndroidX SliceProvider state; its separate ContentProvider base is in Frame.
pub struct SliceProvider<B: Subclass> {
    superclass: ContentProvider,
    business: B,
    permissions: Permissions,
    context: Option<Context>,
    _compat_lock: native_monitor_client::Monitor,
    _compat: Option<()>,
    pinned_uris: std::sync::Mutex<Option<Vec<Option<native_uri_client::Uri>>>>,
    _authority: Option<String>,
    _authorities: Option<Vec<String>>,
}
impl<B: Subclass> SliceProvider<B> {
    /// Original base/AndroidX fields precede the actual subclass's field initializers.
    pub fn new(permissions: Vec<Option<Vec<u16>>>, business: impl FnOnce() -> B)
        -> Result<Self, CallbackFailure> {
        let permissions = Permissions::new(permissions);
        let superclass = ContentProvider::new()?;
        let compat_lock = native_monitor_client::Monitor::new();
        Ok(Self { superclass, permissions, _compat_lock: compat_lock, _compat: None,
            pinned_uris: std::sync::Mutex::new(None),
            context: None, _authority: None, _authorities: None, business: business() })
    }
    /// Original override's super block, then its independent once-only shadow Context tail.
    /// # Safety
    /// Original synchronous Attachment and code-source references remain valid through return.
    unsafe fn attach_info(&mut self, attachment: &image::Attachment, simple_name: &[u16])
        -> Result<(), CallbackFailure> {
        attachment.validate()?;
        let context = Context::from_borrowed(attachment.context.as_ref()
            .ok_or_else(|| protocol("missing original AndroidX SliceProvider Context"))?);
        if image::attach_superclass(attachment, self.superclass.as_reference(), simple_name)? {
            // Original final onCreate() delegates to Settings' real onCreateSliceProvider().
            let code_source = attachment.code_source.as_ref()
                .ok_or_else(|| protocol("missing original SliceProvider code source"))?;
            let _created = self.business.on_create_slice_provider(&context, code_source)?;
        }
        if self.context.is_none() {
            // Preserve the Context commit before authority setup; a later failure does not
            // roll back either the platform base or this original AndroidX field.
            self.context = Some(context);
            let authority = image::string(attachment.authority)
                .map_err(|_| protocol("invalid original SliceProvider authority fact"))?;
            if authority.contains(';') {
                self._authority = None;
                // Original String.split(";") discards trailing empty strings.
                let mut authorities: Vec<String> = authority.split(';').map(str::to_owned).collect();
                while authorities.last().map_or(false, String::is_empty) { authorities.pop(); }
                self._authorities = Some(authorities);
            } else { self._authority = Some(authority); self._authorities = None; }
        }
        Ok(())
    }
    /// Original CoreComponentFactory.getWrapper path at the actual platform API 34.
    pub fn wrapper(self) -> Result<SliceProviderWrapper<B>, CallbackFailure> {
        let superclass = native_slice_provider_client::SliceProvider::new(Some(&self.permissions))?;
        let permissions = (!self.permissions.is_empty()).then(|| self.permissions.clone());
        Ok(SliceProviderWrapper { superclass, inner: self, _auto_grant_permissions: permissions,
            manager: None })
    }
}
/// Original SliceProviderWrapperContainer.SliceProviderWrapper state, not Settings state.
pub struct SliceProviderWrapper<B: Subclass> {
    superclass: native_slice_provider_client::SliceProvider,
    inner: SliceProvider<B>,
    _auto_grant_permissions: Option<Permissions>,
    manager: Option<native_context_sdk::SliceManager>,
}
impl<B: Subclass> SliceProviderWrapper<B> {
    /// Same borrowed platform base for the original image transport's superclass receipt.
    pub fn superclass_reference(&self) -> native_content_provider_abi::Reference {
        self.superclass.superclass_reference()
    }
    /// Original inner.attachInfo → platform super.attachInfo → SECOND manager getter.
    /// An exception leaves exactly the fields already committed by those original calls.
    /// # Safety
    /// Original Attachment/public super invocation is borrowed until this call returns.
    pub unsafe fn attach_info(&mut self, attachment: &image::Attachment, inner_simple_name: &[u16])
        -> Result<(), CallbackFailure> {
        attachment.validate()?;
        self.inner.attach_info(attachment, inner_simple_name)?;
        self.superclass.attach_info(attachment,
            &"SliceProviderWrapper".encode_utf16().collect::<Vec<_>>(), || Ok(self.on_create()))?;
        let context = Context::from_borrowed(attachment.context.as_ref()
            .ok_or_else(|| protocol("missing original SliceProviderWrapper Context"))?);
        self.manager = context.slice_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
        Ok(())
    }
    /// Original wrapper.onCreate result; it is not the inner subclass's virtual hook.
    fn on_create(&self) -> bool { true }
}
fn protocol(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
        format!("NativeBoundary: {message}")))
}
