// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The four original LatinIME BroadcastReceiver allocations. Registration and
//! delivery authority remain with the same Framework/LoadedApk dispatcher.
use super::latin_ime::{LatinIME, invariant};
use native_application_abi::Reference;
use native_context_sdk::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject, ReceiverCallbackError};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Weak};

pub(crate) const RINGER: &str = "android.media.RINGER_MODE_CHANGED";
pub(crate) const PACKAGE_ADDED: &str = "android.intent.action.PACKAGE_ADDED";
pub(crate) const PACKAGE_REMOVED: &str = "android.intent.action.PACKAGE_REMOVED";
pub(crate) const NEW_DICTIONARY: &str = "com.android.inputmethod.dictionarypack.aosp.newdict";
pub(crate) const DUMP: &str = "com.android.inputmethod.latin.DICT_DUMP";
pub(crate) const HIDE: &str = "com.android.inputmethod.latin.HIDE_SOFT_INPUT";
const UNKNOWN_CLIENT: &str = "com.android.inputmethod.dictionarypack.aosp.UNKNOWN_CLIENT";

#[derive(Clone, Copy)]
pub(crate) enum Kind { Ringer, DictionaryPack, DictionaryDump, Hide }
struct Receiver { owner: Weak<LatinIME>, kind: Kind }
pub(crate) fn new(owner: &Arc<LatinIME>, kind: Kind, application: &Reference)
    -> NativeBroadcastReceiverObject {
    let class = match kind {
        // The actual original javac inner-class receipt identifies this
        // BroadcastReceiver as LatinIME$1, not the dialog's LatinIME$2.
        Kind::Ringer => "com.android.inputmethod.latin.LatinIME$1",
        Kind::DictionaryPack => "com.android.inputmethod.latin.DictionaryPackInstallBroadcastReceiver",
        Kind::DictionaryDump => "com.android.inputmethod.latin.DictionaryDumpBroadcastReceiver",
        Kind::Hide => "com.android.inputmethod.latin.LatinIME$HideSoftInputReceiver",
    };
    NativeBroadcastReceiverObject::new_with_source(class,
        Box::new(Receiver { owner: Arc::downgrade(owner), kind }), Some(application))
}
impl NativeBroadcastReceiver for Receiver {
    fn on_receive(&self, _receiver: &NativeBroadcastReceiverObject,
        delivery: &BroadcastDelivery, _pending: &mut BroadcastPendingResult,
        _actual_outer: &Reference) -> Result<(), ReceiverCallbackError> {
        self.receive(delivery).map_err(ReceiverCallbackError::Original)
    }
}
impl Receiver {
    fn receive(&self, delivery: &BroadcastDelivery) -> Result<(), CallbackFailure> {
        let action = delivery.intent.action.as_deref();
        match self.kind {
            Kind::Ringer => {
                // Original action.equals throws for null before touching Audio.
                if action.ok_or_else(native_throwable_sdk::null_pointer_failure)? == RINGER {
                    super::audio_feedback::AudioAndHapticFeedbackManager::get_instance()
                        .on_ringer_mode_changed()?;
                }
                Ok(())
            }
            Kind::DictionaryPack => {
                let owner = self.owner.upgrade().ok_or_else(|| invariant(
                    "registered dictionary receiver lost its original outer Service"))?;
                // Original Context.getPackageManager precedes every action.equals.
                let _manager = owner.base()?.package_manager()?;
                let action = action.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if action == PACKAGE_ADDED {
                    let Some(package) = &delivery.intent.data.scheme_specific_part else { return Ok(()); };
                    let package: Vec<u16> = package.encode_utf16().collect();
                    super::target_package::remove_cached_package_info(Some(&package))?;
                    return Err(invariant("DictionaryPack receiver GET_PROVIDERS query is not paired"));
                }
                if action == PACKAGE_REMOVED && !delivery.intent.extra_replacing.unwrap_or(false)
                    || action == NEW_DICTIONARY {
                    return owner.reset_suggest_main_dictionary();
                }
                if action == UNKNOWN_CLIENT {
                    let message: Vec<u16> = format!("Called with intent {action} but we have a reference to the service: this should never happen")
                        .encode_utf16().collect();
                    let _ = native_log_output::error_nullable(native_log_output::MAIN,
                        Some(&"DictionaryPackInstallBroadcastReceiver".encode_utf16().collect::<Vec<_>>()),
                        Some(&message))?;
                }
                Ok(())
            }
            Kind::DictionaryDump => {
                if action.ok_or_else(native_throwable_sdk::null_pointer_failure)? == DUMP {
                    return Err(invariant("DictionaryDump Intent string-extra/debug consumer is not paired"));
                }
                Ok(())
            }
            Kind::Hide => {
                if action == Some(HIDE) {
                    return Err(invariant("HideSoftInputReceiver requestHideSelf positive callback is not paired"));
                }
                Err(invariant("HideSoftInputReceiver unexpected Intent.toString diagnostic is not paired"))
            }
        }
    }
}
