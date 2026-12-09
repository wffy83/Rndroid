// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Positive stale-source mutation is not part of460's recovered empty calls and
//! voicemail_status loops. Keep an explicit boundary if the real scan selects it.
use super::voicemail_provider::VoicemailContentProvider;
use native_handler_runtime::CallbackFailure;

pub(crate) fn remove_content(
    _provider: &VoicemailContentProvider,
    _package: &[u16],
) -> Result<(), CallbackFailure> {
    Err(unpaired())
}
pub(crate) fn remove_status(
    _provider: &VoicemailContentProvider,
    _package: &[u16],
) -> Result<(), CallbackFailure> {
    Err(unpaired())
}
fn unpaired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Other,
        "Voicemail nonempty stale-source cleanup is not paired",
    ))
}
