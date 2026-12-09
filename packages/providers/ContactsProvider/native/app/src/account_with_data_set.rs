// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Contacts AccountWithDataSet value, including the one system-resource
//! LOCAL instance. Empty strings normalize to null, not to a fabricated account.
use native_account_sdk::Account;
use native_handler_runtime::CallbackFailure;
use once_cell::sync::OnceCell;

#[derive(Clone, Eq, PartialEq)]
pub(crate) struct AccountWithDataSet {
    name: Option<Vec<u16>>,
    account_type: Option<Vec<u16>>,
    data_set: Option<Vec<u16>>,
}

static LOCAL: OnceCell<Result<AccountWithDataSet, CallbackFailure>> = OnceCell::new();

fn empty_to_null(value: Option<&[u16]>) -> Option<Vec<u16>> {
    value.filter(|value| !value.is_empty()).map(<[u16]>::to_vec)
}
fn string_hash(value: Option<&[u16]>) -> i32 {
    value.unwrap_or_default().iter().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
    })
}

impl AccountWithDataSet {
    pub(crate) fn new(
        name: Option<&[u16]>,
        account_type: Option<&[u16]>,
        data_set: Option<&[u16]>,
    ) -> Result<Self, CallbackFailure> {
        Self::local()?;
        Ok(Self::from_fields(name, account_type, data_set))
    }
    fn from_fields(
        name: Option<&[u16]>,
        account_type: Option<&[u16]>,
        data_set: Option<&[u16]>,
    ) -> Self {
        Self {
            name: empty_to_null(name),
            account_type: empty_to_null(account_type),
            data_set: empty_to_null(data_set),
        }
    }

    // These are the generated framework R.string IDs, not strings from the
    // package Context. Resources.getSystem is evaluated only for this original
    // class's LOCAL initialization, and both resource reads keep their order.
    pub(crate) fn local() -> Result<&'static Self, CallbackFailure> {
        LOCAL
            .get_or_init(|| {
                let name = native_system_resources_client::system_string_classified(
                    super::resource_ids::framework::CONFIG_RAWCONTACTSLOCALACCOUNTNAME,
                )
                .map_err(
                    native_system_resources_client::ResourceReadError::into_callback_failure,
                )?;
                let account_type = native_system_resources_client::system_string_classified(
                    super::resource_ids::framework::CONFIG_RAWCONTACTSLOCALACCOUNTTYPE,
                )
                .map_err(
                    native_system_resources_client::ResourceReadError::into_callback_failure,
                )?;
                Ok(Self::from_fields(
                    Some(&name.encode_utf16().collect::<Vec<_>>()),
                    Some(&account_type.encode_utf16().collect::<Vec<_>>()),
                    None,
                ))
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    #[allow(dead_code)] // Retained original alternate constructor, outside the selected caller.
    pub(crate) fn from_account(account: &Account) -> Result<Self, CallbackFailure> {
        // The original Account overload ignores its dataSet argument and passes
        // null; it does not manufacture a new Framework Account for comparison.
        Self::local()?;
        Ok(Self::from_fields(
            Some(&account.name()),
            Some(&account.account_type()),
            None,
        ))
    }

    pub(crate) fn name(&self) -> Option<&[u16]> {
        self.name.as_deref()
    }
    pub(crate) fn account_type(&self) -> Option<&[u16]> {
        self.account_type.as_deref()
    }
    pub(crate) fn data_set(&self) -> Option<&[u16]> {
        self.data_set.as_deref()
    }
    pub(crate) fn is_local(&self, local: &Self) -> bool {
        self == local
            || (self.name.is_none() && self.account_type.is_none() && self.data_set.is_none())
    }
    pub(crate) fn in_system_accounts(&self, accounts: &[Account]) -> bool {
        accounts.iter().any(|account| {
            Some(account.name()).as_deref() == self.name()
                && Some(account.account_type()).as_deref() == self.account_type()
        })
    }
    pub(crate) fn in_sim_accounts(
        &self,
        accounts: &[super::account_queries::SimAccountFields],
    ) -> bool {
        accounts.iter().any(|account| {
            account.name.as_deref() == self.name()
                && account.account_type.as_deref() == self.account_type()
        })
    }
    pub(crate) fn java_hash_code(&self) -> i32 {
        string_hash(self.name())
            .wrapping_mul(31)
            .wrapping_add(string_hash(self.account_type()))
            .wrapping_mul(31)
            .wrapping_add(string_hash(self.data_set()))
    }
    #[allow(dead_code)] // Original diagnostic representation, not readiness or a synthetic read.
    pub(crate) fn to_string_utf16(&self) -> Vec<u16> {
        let mut text: Vec<_> = "AccountWithDataSet {name=".encode_utf16().collect();
        text.extend_from_slice(self.name().unwrap_or(&[110, 117, 108, 108]));
        text.extend(", type=".encode_utf16());
        text.extend_from_slice(self.account_type().unwrap_or(&[110, 117, 108, 108]));
        text.extend(", dataSet=".encode_utf16());
        text.extend_from_slice(self.data_set().unwrap_or(&[110, 117, 108, 108]));
        text.push(b'}' as u16);
        text
    }
}
