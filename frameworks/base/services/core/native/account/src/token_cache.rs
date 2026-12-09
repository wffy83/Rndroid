// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/accounts/TokenCache.java
// Copyright (C) 2015 The Android Open Source Project

//! Android 14 `TokenCache`: per-user, 64k UTF-16-character custom-token LRU.

use crate::native_account_state::model::{account_key, Account, AccountKey};
use std::collections::{BTreeMap, BTreeSet};

const MAX_CACHE_CHARS: usize = 64_000;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct TokenKey {
    account: AccountKey,
    token_type: String,
    package_name: String,
    signature_digest: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CachedToken {
    pub token: String,
    pub expiry_epoch_millis: i64,
}

struct Entry {
    value: CachedToken,
    sequence: u64,
    chars: usize,
}

#[derive(Default)]
pub struct TokenCache {
    entries: BTreeMap<TokenKey, Entry>,
    by_token: BTreeMap<(String, String), BTreeSet<TokenKey>>,
    by_account: BTreeMap<AccountKey, BTreeSet<TokenKey>>,
    current_chars: usize,
    next_sequence: u64,
}

impl TokenCache {
    #[allow(clippy::too_many_arguments)]
    pub fn put(
        &mut self,
        account: &Account,
        token: Option<&str>,
        token_type: &str,
        package_name: &str,
        signature_digest: &[u8],
        expiry_epoch_millis: i64,
        now_epoch_millis: i64,
    ) {
        let Some(token) = token else {
            return;
        };
        if now_epoch_millis > expiry_epoch_millis {
            return;
        }
        let key = TokenKey {
            account: account_key(account),
            token_type: token_type.to_owned(),
            package_name: package_name.to_owned(),
            signature_digest: signature_digest.to_vec(),
        };
        if let Some(previous) = self.entries.remove(&key) {
            self.current_chars = self.current_chars.saturating_sub(previous.chars);
            self.unlink_key(&key, &previous.value.token);
        }
        let chars = token.encode_utf16().count();
        self.next_sequence = self.next_sequence.wrapping_add(1);
        let value = CachedToken {
            token: token.to_owned(),
            expiry_epoch_millis,
        };
        self.by_token
            .entry((account.account_type.clone(), token.to_owned()))
            .or_default()
            .insert(key.clone());
        self.by_account
            .entry(account_key(account))
            .or_default()
            .insert(key.clone());
        self.current_chars = self.current_chars.saturating_add(chars);
        self.entries.insert(
            key,
            Entry {
                value,
                sequence: self.next_sequence,
                chars,
            },
        );
        self.trim_to_size();
    }

    pub fn get(
        &mut self,
        account: &Account,
        token_type: &str,
        package_name: &str,
        signature_digest: &[u8],
        now_epoch_millis: i64,
    ) -> Option<CachedToken> {
        let key = TokenKey {
            account: account_key(account),
            token_type: token_type.to_owned(),
            package_name: package_name.to_owned(),
            signature_digest: signature_digest.to_vec(),
        };
        let expired_token = self.entries.get(&key).and_then(|entry| {
            (now_epoch_millis >= entry.value.expiry_epoch_millis).then(|| entry.value.token.clone())
        });
        if let Some(token) = expired_token {
            self.remove_token(&account.account_type, &token);
            return None;
        }
        let entry = self.entries.get_mut(&key)?;
        self.next_sequence = self.next_sequence.wrapping_add(1);
        entry.sequence = self.next_sequence;
        Some(entry.value.clone())
    }

    pub fn remove_token(&mut self, account_type: &str, token: &str) {
        let map_key = (account_type.to_owned(), token.to_owned());
        let Some(keys) = self.by_token.remove(&map_key) else {
            return;
        };
        for key in keys {
            self.remove_key(&key);
        }
    }

    pub fn remove_account(&mut self, account: &Account) {
        let account_key = account_key(account);
        let Some(keys) = self.by_account.remove(&account_key) else {
            return;
        };
        for key in keys {
            self.remove_key(&key);
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    fn trim_to_size(&mut self) {
        while self.current_chars > MAX_CACHE_CHARS {
            let Some(key) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.sequence)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            // AOSP's entryRemoved removes the whole reverse token group when one LRU entry goes.
            let Some(token) = self.entries.get(&key).map(|entry| entry.value.token.clone()) else {
                continue;
            };
            self.remove_token(&key.account.account_type, &token);
        }
    }

    fn remove_key(&mut self, token_key: &TokenKey) {
        let Some(entry) = self.entries.remove(token_key) else {
            return;
        };
        self.current_chars = self.current_chars.saturating_sub(entry.chars);
        let map_key = (token_key.account.account_type.clone(), entry.value.token);
        if let Some(keys) = self.by_token.get_mut(&map_key) {
            keys.remove(token_key);
            if keys.is_empty() {
                self.by_token.remove(&map_key);
            }
        }
        if let Some(keys) = self.by_account.get_mut(&token_key.account) {
            keys.remove(token_key);
            if keys.is_empty() {
                self.by_account.remove(&token_key.account);
            }
        }
    }

    fn unlink_key(&mut self, key: &TokenKey, token: &str) {
        let token_group = (key.account.account_type.clone(), token.to_owned());
        if let Some(keys) = self.by_token.get_mut(&token_group) {
            keys.remove(key);
            if keys.is_empty() {
                self.by_token.remove(&token_group);
            }
        }
        if let Some(keys) = self.by_account.get_mut(&key.account) {
            keys.remove(key);
            if keys.is_empty() {
                self.by_account.remove(&key.account);
            }
        }
    }
}
