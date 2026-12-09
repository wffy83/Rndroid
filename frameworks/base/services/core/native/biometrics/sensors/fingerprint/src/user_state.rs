// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FingerprintUserState subclass. XML parsing and serialization retain
//! the inherited user/file/async/rollback owner, not a second Fingerprint database.
use crate::native_biometric_sensors::user_state::{BiometricUserState, StateCodec, serializer_failure};
use native_framework::{native_biometric_interfaces::fingerprint::{Fingerprint, Identifier},
    native_context_impl::NativeApplicationContext, native_handler_runtime::CallbackFailure,
    native_throwable_sdk as throwable, native_xml as xml};
use std::{io, sync::Arc};

/// Original specialization of BiometricUserState<Fingerprint>.
pub type FingerprintUserState = BiometricUserState<Fingerprint>;
struct FingerprintCodec;
impl StateCodec<Fingerprint> for FingerprintCodec {
    fn biometrics_tag(&self) -> &'static str { "fingerprints" }
    fn copied(&self, values: &[Arc<Fingerprint>]) -> Vec<Arc<Fingerprint>> {
        values.iter().map(|value| value.copied()).collect()
    }
    fn parse(&self, reader: &mut xml::ResolvedReader, outer_depth: usize,
        values: &mut Vec<Arc<Fingerprint>>) -> io::Result<()> {
        loop {
            match reader.next_event()? {
                xml::Event::EndDocument => break,
                xml::Event::End { depth, .. } if depth <= outer_depth => break,
                xml::Event::Start(element) if element.name == "fingerprint" => {
                    // Exact original attribute order and strict typed conversion.
                    let name = element.utf16("name").map(Arc::<[u16]>::from);
                    let group = element.strict_integer_exception("groupId")?;
                    let finger = element.strict_integer_exception("fingerId")?;
                    let device = element.strict_long_exception("deviceId")?;
                    values.push(Fingerprint::new(name, group, finger, device));
                }
                _ => {},
            }
        }
        Ok(())
    }
    fn write(&self, serializer: &mut xml::serializer::ResolvedSerializer<'_>,
        values: &[Arc<Fingerprint>]) -> Result<(), CallbackFailure> {
        serializer.start_tag("fingerprints").map_err(serializer_failure)?;
        for value in values {
            serializer.start_tag("fingerprint").map_err(serializer_failure)?;
            serializer.attribute_int("fingerId", value.biometric_id()).map_err(serializer_failure)?;
            // Original fp.getName().toString dereference before serializer.attribute.
            let name = value.name().ok_or_else(throwable::null_pointer_failure)?;
            serializer.attribute_utf16("name", &name).map_err(serializer_failure)?;
            serializer.attribute_int("groupId", value.group_id()).map_err(serializer_failure)?;
            serializer.attribute_long("deviceId", value.device_id()).map_err(serializer_failure)?;
            serializer.end_tag("fingerprint").map_err(serializer_failure)?;
        }
        serializer.end_tag("fingerprints").map_err(serializer_failure)
    }
}
/// Same original FingerprintUserState constructor, no caller-local file parsing.
pub fn new(context: Arc<NativeApplicationContext>, user: i32, file_name: &[u16])
    -> Result<Arc<FingerprintUserState>, CallbackFailure> {
    BiometricUserState::new(context, user, file_name, Arc::new(FingerprintCodec))
}
