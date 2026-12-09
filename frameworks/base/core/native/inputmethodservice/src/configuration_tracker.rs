// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ImsConfigurationTracker. Its last-known configuration is an
//! intentional copy, distinct from the live WindowToken/Service callback object.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_configuration::ConfigurationReference;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::Resources;
use std::sync::Mutex;

struct Fields {
    last_known: Option<ConfigurationReference>,
    handled_changes: i32,
    initialized: bool,
}

pub(crate) struct ImsConfigurationTracker { fields: Mutex<Fields> }
impl ImsConfigurationTracker {
    pub(crate) fn new() -> Self {
        Self { fields: Mutex::new(Fields {
            last_known: None, handled_changes: 0, initialized: false,
        }) }
    }

    pub(crate) fn on_initialize(&self, handled_changes: i32) -> Result<(), CallbackFailure> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.initialized {
            drop(fields);
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"onInitialize can be called only once.".to_utf16_vec())));
        }
        // Original commit order: mInitialized before mHandledConfigChanges.
        fields.initialized = true;
        fields.handled_changes = handled_changes;
        Ok(())
    }

    /// InputMethodService.initConfigurationTracker, using one fresh getServiceInfo
    /// result rather than the IMMS registry's older ResolveInfo or a second query.
    pub(crate) fn initialize_from_service(&self,
        service: &dyn crate::native_abstract_input_method_service::service::InputMethodServiceCallbacks) -> Result<(), CallbackFailure> {
        let component = service.ime_component()?;
        let id = component.flatten_to_short_string();
        let result = (|| {
            service.package_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .service_info_facts(&component, 0x8080)
        })();
        let info = match result {
            Ok(info) => info,
            Err(failure) if native_throwable_sdk::has_catch_membership(&failure,
                native_throwable_sdk::CatchMembership::NameNotFound) => {
                wtf(&format!("Unable to find input method {id}"), &failure)?;
                return Ok(());
            }
            Err(failure) => return Err(failure),
        };
        let mut parser = None;
        let mut array = None;
        let result = (|| {
            // loadXmlMetaData independently evaluates getPackageManager. Its
            // ApplicationInfo/resource paths belong to this SAME ServiceInfo.
            let package = service.package_manager()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            parser = package.load_service_xml_metadata(&info, "android.view.im")?;
            // The original evaluates getResources and obtains the unthemed array
            // BEFORE its explicit parser-null check, without advancing the parser.
            let resources = service.resources()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            array = Some(resources.obtain_attributes_nullable(parser.as_mut(),
                &native_system_resources_client::styleables::INPUTMETHOD)?);
            if parser.is_none() {
                // AssetManager's preceding requireNonNull("parser") owns this
                // actual failure. A successful null-parser result is a Native
                // provider contract violation, not a synthetic XmlPullParserException.
                return Err(invariant("obtainAttributes unexpectedly accepted a null parser"));
            }
            let handled = array.as_ref().expect("completed original array obtain")
                .get_int_classified(native_system_resources_client::styleables::INPUTMETHOD_CONFIGCHANGES, 0)?;
            self.on_initialize(handled)
        })();
        // Java try-with-resources closes in reverse declaration order, before
        // entering catch. A failure keeps the primary and actual suppression;
        // XmlBlock.Parser.close is the existing void/no-throw same-object operation.
        let result = match array.as_mut() {
            Some(array) => finish_array(result, array.recycle_classified()),
            None => result,
        };
        if let Some(parser) = parser.as_mut() { parser.close(); }
        match result {
            Ok(()) => Ok(()),
            Err(failure) if is_exception(&failure) =>
                wtf(&format!("Unable to load input method {id}"), &failure),
            Err(failure) => Err(failure),
        }
    }

    pub(crate) fn on_bind_input(&self, resources: Option<&Resources>) -> Result<(), CallbackFailure> {
        let needs_configuration = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !fields.initialized { return Ok(()); }
            fields.last_known.is_none() && resources.is_some()
        };
        if needs_configuration {
            let resources = resources.expect("original nullable Resources gate");
            // The typed Resources capability is the original allocating owner.
            // Only this getConfiguration result is read, then the original
            // Configuration copy constructor is applied at this actual point.
            let configuration = unsafe { crate::native_system_resources::reference_configuration_object(
                resources.borrowed_handle()).map_err(
                    native_system_resources_client::ResourceReadError::into_callback_failure)? };
            let copied = ConfigurationReference::from_value(configuration.copy_for_set_to()?);
            let retired = std::mem::replace(&mut self.fields.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).last_known, Some(copied));
            drop(retired);
        }
        Ok(())
    }

    /// Original diff/reset/copy lifecycle for InputMethodService.onConfigurationChanged.
    pub(crate) fn on_configuration_changed(&self, new_configuration: Option<&ConfigurationReference>,
        reset: impl FnOnce() -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        let (last_known, handled_changes) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !fields.initialized { return Ok(()); }
            (fields.last_known.clone(), fields.handled_changes)
        };
        let diff = match last_known {
            Some(last_known) => last_known.diff_public_only(
                new_configuration.ok_or_else(native_throwable_sdk::null_pointer_failure)?)?,
            None => u32::MAX, // Original CONFIG_CHANGED = -1.
        };
        if diff & !(handled_changes as u32) != 0 {
            // No storage guard spans the original runnable/virtual callbacks.
            // Reentry sees the OLD last-known copy, just as in the Java owner.
            reset()?;
        }
        if diff != 0 {
            // Copy AFTER reset has returned normally. That callback may have
            // mutated the same live Configuration object; an early snapshot
            // here would incorrectly discard those visible changes.
            let copied = ConfigurationReference::from_value(
                new_configuration.ok_or_else(native_throwable_sdk::null_pointer_failure)?.copy_for_set_to()?);
            let retired = std::mem::replace(&mut self.fields.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).last_known, Some(copied));
            drop(retired);
        }
        Ok(())
    }
}

fn is_exception(failure: &CallbackFailure) -> bool {
    let Some(readout) = native_throwable_sdk::borrowed_readout(failure) else { return false; };
    if readout.context.is_null() || readout.operations.java_error || readout.operations.thread_death {
        return false;
    }
    readout.operations.runtime_exception || readout.operations.unknown_host || readout.operations.dead_system
        || native_throwable_sdk::has_catch_membership(failure, native_throwable_sdk::CatchMembership::NameNotFound)
        || native_throwable_sdk::has_catch_membership(failure, native_throwable_sdk::CatchMembership::XmlPullParser)
}
fn wtf(message: &str, failure: &CallbackFailure) -> Result<(), CallbackFailure> {
    let cause = native_throwable_sdk::retained_cause(failure).ok_or_else(|| failure.clone())?;
    // The retained cause transfers exactly once to the original Log.wtf owner.
    unsafe { crate::native_log_wtf::wtf_exception(crate::native_log_wtf::MAIN, "InputMethodService", message, cause) }
        .map(|_| ()).map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)
}
fn finish_array(primary: Result<(), CallbackFailure>, close: Result<(), CallbackFailure>)
    -> Result<(), CallbackFailure> {
    match (primary, close) {
        (result, Ok(())) => result,
        (Ok(()), Err(close)) => Err(close),
        (Err(primary), Err(close)) => {
            let Some(readout) = native_throwable_sdk::borrowed_readout(&primary) else {
                return Err(CallbackFailure::new(NativeCloseFailure { primary, close }));
            };
            // Only retain the secondary root after the primary has a real
            // suppression receiver. Cause ownership transfers to add_suppressed;
            // it must not be created on a branch that cannot consume it.
            let Some(cause) = native_throwable_sdk::retained_cause(&close) else {
                return Err(CallbackFailure::new(NativeCloseFailure { primary, close }));
            };
            unsafe { native_throwable_sdk::add_suppressed(readout, cause) }?;
            Err(primary)
        }
    }
}
#[derive(Debug)]
struct NativeCloseFailure { primary: CallbackFailure, close: CallbackFailure }
impl std::fmt::Display for NativeCloseFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "Native typed-array close failed after {}; close: {}", self.primary, self.close)
    }
}
impl std::error::Error for NativeCloseFailure {}
fn invariant(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, message))
}
