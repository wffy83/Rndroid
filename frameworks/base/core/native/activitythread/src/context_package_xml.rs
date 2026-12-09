// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ApplicationPackageManager.getXml for an already resolved ApplicationInfo resource view.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::NativeContextPackageManager;
use native_system_resources_client::{ResourceReadError, XmlResourceParser};

/// Failures outside the original getXml catch set, including failures while printing its warning.
#[derive(Debug)]
pub enum PackageXmlError {
    /// Original resource construction failure outside the catch set; no Throwable recapture.
    Construction(native_handler_runtime::CallbackFailure),
    /// An unclassified resource failure with its retained producer exception when available.
    Resource(ResourceReadError),
    /// Original Log.w Throwable rendering failed, so getXml did not reach its null return.
    Logging(native_handler_runtime::CallbackFailure),
}
impl std::fmt::Display for PackageXmlError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Construction(error) => std::fmt::Display::fmt(error, out),
            Self::Resource(error) => error.fmt(out),
            Self::Logging(error) => std::fmt::Display::fmt(error, out),
        }
    }
}
impl std::error::Error for PackageXmlError {}

impl PackageXmlError {
    /// Transfers retained producer state, never reconstructing a Throwable from its text.
    /// Construction and logging preserve their original callback failure. An unknown resource
    /// failure retains its payload without inventing Android exception readout.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        match self {
            Self::Construction(original) | Self::Logging(original) => original,
            Self::Resource(mut error) => {
                if let Some(original) = error.original.take() {
                    let status = binder::Status::from(binder::StatusCode::UNKNOWN_ERROR)
                        .with_local_exception(original);
                    return native_binder_death::failure::status_to_callback_failure(status);
                }
                native_handler_runtime::CallbackFailure::new(Self::Resource(error))
            }
        }
    }
}

// CallbackFailure::uncaught acquires a separate lease over the same Throwable.
// Logging borrows its readout; this wrapper releases only that acquired reference.
struct ExceptionLease(native_thread_client::UncaughtFailure);
impl Drop for ExceptionLease {
    fn drop(&mut self) {
        if !self.0.error.payload.is_null() {
            if let Some(destroy) = self.0.error.destroy {
                unsafe { destroy(self.0.error.payload); }
            }
        }
    }
}

fn log_runtime(package: &str, id: u32,
    view: native_throwable_print_abi::BorrowedException) -> Result<(), PackageXmlError> {
    let tag: Vec<u16> = "PackageManager".to_utf16_vec();
    let message: Vec<u16> = format!("Failure retrieving xml 0x{id:x} in package {package}")
        .to_utf16_vec();
    unsafe { crate::native_log_output::write_exception_utf16(
        crate::native_log_output::MAIN, 5, &tag, &message, view) }
        .map_err(|failure| {
            #[cfg(target_os = "android")]
            let failure = crate::native_log_output::LogPrintFailure::into_callback_failure(failure);
            #[cfg(not(target_os = "android"))]
            let failure = native_handler_runtime::CallbackFailure::new(
                crate::native_log_wtf::LogPrintFailure::from(failure));
            PackageXmlError::Logging(failure)
        })?;
    Ok(())
}

impl NativeContextPackageManager {
    /// Original non-null ApplicationInfo branch of getXml. The resource view must come from
    /// the same ProviderInfo query, not from a subsequent getApplicationInfo(packageName).
    #[allow(clippy::result_large_err)] // Retain the original logging/Throwable payload without boxing.
    pub fn xml_for_resolved_application(&self, package: &str, id: u32,
        info: &crate::native_package_client::ApplicationResources)
        -> Result<Option<XmlResourceParser>, PackageXmlError> {
        let resources = match self.resources_for_resolved_application_optional(info) {
            Ok(resources) => resources,
            Err(error) => {
                if let Some(original) = error.uncaught().map(ExceptionLease) {
                    let view = original.0.readout;
                    if !view.context.is_null()
                        && view.operations.runtime_exception && !view.operations.java_error {
                        log_runtime(package, id, view)?;
                        return Ok(None);
                    }
                }
                // Error and unknown Native failures are outside getXml's Runtime catch.
                return Err(PackageXmlError::Construction(error));
            }
        };
        let Some(resources) = resources else {
            // getResourcesForApplication's null Resources -> NameNotFoundException catch.
            crate::native_log_output::warning(crate::native_log_output::MAIN, "PackageManager",
                &format!("Failure retrieving resources for {}", info.packageName));
            return Ok(None);
        };
        match resources.xml_classified(id) {
            Ok(parser) => Ok(Some(parser)),
            Err(error) => {
                let Some(original) = error.original.as_ref() else {
                    return Err(PackageXmlError::Resource(error));
                };
                let Some(operations) = (unsafe { original.readout()
                    .cast::<native_throwable_print_abi::LocalExceptionReadout>().as_ref() }) else {
                    return Err(PackageXmlError::Resource(error));
                };
                if !operations.runtime_exception || operations.java_error {
                    return Err(PackageXmlError::Resource(error));
                }
                let view = native_throwable_print_abi::BorrowedException {
                    context: original.object(), operations: *operations,
                };
                log_runtime(package, id, view)?;
                Ok(None)
            }
        }
    }
}
