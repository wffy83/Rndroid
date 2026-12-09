// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Actual manifest-selected AndroidX InitializationProvider, constructed by the same factory.
//! It inherits attachInfo; no SystemUI ContextInitializer injection belongs to this class.
use native_content_provider_client::ContentProvider;
use native_content_provider_image_abi as image;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
mod resources { include!(concat!(env!("OUT_DIR"), "/systemui_startup_resource_ids.rs")); }

pub struct InitializationProvider {
    superclass: ContentProvider,
    startup: Arc<native_androidx_startup_runtime::ClassFields>,
    process: Arc<native_androidx_lifecycle_process::ClassFields>,
}
impl InitializationProvider {
    pub fn new(startup: Arc<native_androidx_startup_runtime::ClassFields>,
        process: Arc<native_androidx_lifecycle_process::ClassFields>) -> Result<Self, CallbackFailure> {
        // Original inherited default constructor allocates its actual Framework superclass
        // before subclass members. No PM/resource/lifecycle work happens in this constructor.
        let superclass = ContentProvider::new()?;
        Ok(Self { superclass, startup, process })
    }
    pub fn superclass_reference(&self) -> native_content_provider_abi::Reference {
        self.superclass.as_reference()
    }
    /// Original inherited attachInfo and final onCreate, using the SAME host receipt.
    /// # Safety
    /// Paired original Context, superclass invocation and already-published Application
    /// are borrowed synchronously. Host retains its independent code root through return.
    pub unsafe fn attach_info(&self, attachment: &image::Attachment) -> Result<(), CallbackFailure> {
        attachment.validate()?;
        let source = unsafe { attachment.source_binding() }?;
        let _root = source.rooted().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe, "NativeBoundary: Startup Provider Application retired")))?;
        let result = (|| {
            if unsafe { image::attach_superclass(attachment, self.superclass.as_reference(),
                &"InitializationProvider".encode_utf16().collect::<Vec<_>>()) }? {
                let context = unsafe { attachment.context.as_ref() }.map(Context::from_borrowed);
                let _created = native_androidx_startup_runtime::provider_on_create(&self.startup,
                    context.as_ref(), &source, resources::ANDROIDX_STARTUP,
                    |context, source, eager| self.process.initialize(context, source, eager)
                        .map(|owner| owner as native_androidx_startup_runtime::InitializerResult))?;
            }
            Ok(())
        })();
        result
    }
    /// query/getType/insert/delete/update share the original final IllegalStateException body.
    pub fn disallowed_request() -> CallbackFailure {
        native_throwable_sdk::illegal_state_message(Some(
            &"Not allowed.".encode_utf16().collect::<Vec<_>>()))
    }
}
