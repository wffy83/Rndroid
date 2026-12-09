// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The two GateKeeper results consumed by the full-user LockSettings check.

#[derive(Debug, PartialEq, Eq)]
pub(in crate::locksettings_storage) enum CredentialVerification<T> {
    Rejected,
    Retry(i32),
    Verified(T),
}

impl<T> CredentialVerification<T> {
    pub(in crate::locksettings_storage) fn confirm<E>(self, verify: impl FnOnce(T) -> Result<Self, E>) -> Result<Self, E> {
        let Self::Verified(proof) = self else { return Ok(self); };
        // LockSettingsService preserves the initial timeout, but rejects any
        // unsuccessful second verification of an already-unwrapped SP.
        match verify(proof)? {
            Self::Retry(_) | Self::Rejected => Ok(Self::Rejected),
            verified => Ok(verified),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::CredentialVerification::*;

    #[test]
    fn initial_retry_and_rejection_do_not_request_confirmation() {
        let unexpected = |_: u32| panic!("confirmation after failed initial check");
        assert_eq!(Retry(1400).confirm::<()>(unexpected), Ok(Retry(1400)));
        assert_eq!(Rejected.confirm::<()>(unexpected), Ok(Rejected));
    }

    #[test]
    fn successful_initial_check_requires_a_fresh_confirmed_result() {
        assert_eq!(Verified(1).confirm::<()>(|proof| Ok(Verified(proof + 1))), Ok(Verified(2)));
        assert_eq!(Verified(1).confirm::<()>(|_| Ok(Retry(800))), Ok(Rejected));
        assert_eq!(Verified(1).confirm::<()>(|_| Ok(Rejected)), Ok(Rejected));
        assert_eq!(Verified(1).confirm(|_| Err("storage failure")), Err("storage failure"));
    }
}
