// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Process-lifetime AES-CBC/HMAC envelope used by start/finish Account sessions.

use crate::native_account_state::model::{Account, AccountBundle, AccountError, AccountValue};
use openssl::hmac::HmacCtx;
use openssl::md::Md;
use openssl::rand::rand_bytes;
use openssl::symm::{decrypt, encrypt, Cipher};
use std::collections::BTreeMap;

const MAGIC: &[u8; 5] = b"NACC1";
const IV_LENGTH: usize = 16;
const ENCRYPTION_KEY_LENGTH: usize = 16;
const MAC_KEY_LENGTH: usize = 32;
const MAX_SESSION_BYTES: usize = 4 * 1024 * 1024;
const MAX_COLLECTION_ITEMS: usize = 65_536;

/// Keys never leave the Account authority process; restart invalidates outstanding sessions.
pub struct CryptoHelper {
    encryption_key: [u8; ENCRYPTION_KEY_LENGTH],
    mac_key: [u8; MAC_KEY_LENGTH],
}

impl CryptoHelper {
    pub fn new() -> Result<Self, AccountError> {
        let mut encryption_key = [0; ENCRYPTION_KEY_LENGTH];
        let mut mac_key = [0; MAC_KEY_LENGTH];
        rand_bytes(&mut encryption_key).map_err(crypto_error)?;
        rand_bytes(&mut mac_key).map_err(crypto_error)?;
        Ok(Self {
            encryption_key,
            mac_key,
        })
    }

    pub fn encrypt_bundle(&self, bundle: &AccountBundle) -> Result<Vec<u8>, AccountError> {
        let clear = encode_bundle(bundle)?;
        let mut iv = [0; IV_LENGTH];
        rand_bytes(&mut iv).map_err(crypto_error)?;
        let cipher = encrypt(
            Cipher::aes_128_cbc(),
            &self.encryption_key,
            Some(&iv),
            &clear,
        )
        .map_err(crypto_error)?;
        let mac = self.create_mac(&cipher, &iv)?;
        let mut envelope =
            Vec::with_capacity(MAGIC.len() + 4 + cipher.len() + mac.len() + iv.len());
        envelope.extend_from_slice(MAGIC);
        put_u32(&mut envelope, checked_u32(cipher.len())?);
        envelope.extend_from_slice(&cipher);
        envelope.extend_from_slice(&mac);
        envelope.extend_from_slice(&iv);
        Ok(envelope)
    }

    pub fn decrypt_bundle(&self, envelope: &[u8]) -> Result<Option<AccountBundle>, AccountError> {
        if envelope.len() < MAGIC.len() + 4 + 32 + IV_LENGTH || !envelope.starts_with(MAGIC) {
            return Ok(None);
        }
        let mut cursor = Cursor::new(&envelope[MAGIC.len()..]);
        let cipher_length = cursor.u32()? as usize;
        if cipher_length == 0 || cipher_length > MAX_SESSION_BYTES {
            return Ok(None);
        }
        let cipher = cursor.bytes(cipher_length)?;
        let mac = cursor.bytes(32)?;
        let iv = cursor.bytes(IV_LENGTH)?;
        if cursor.remaining() != 0 {
            return Ok(None);
        }
        let expected = self.create_mac(cipher, iv)?;
        if !constant_time_equal(mac, &expected) {
            return Ok(None);
        }
        let clear = decrypt(
            Cipher::aes_128_cbc(),
            &self.encryption_key,
            Some(iv),
            cipher,
        )
        .map_err(crypto_error)?;
        decode_bundle(&clear).map(Some)
    }

    fn create_mac(&self, cipher: &[u8], iv: &[u8]) -> Result<Vec<u8>, AccountError> {
        let mut context = HmacCtx::new(&self.mac_key, Md::sha256()).map_err(crypto_error)?;
        context.update(cipher).map_err(crypto_error)?;
        context.update(iv).map_err(crypto_error)?;
        let mut output = [0_u8; 32];
        let size = context.finalize(&mut output).map_err(crypto_error)?;
        Ok(output[..size].to_vec())
    }
}

fn encode_bundle(bundle: &AccountBundle) -> Result<Vec<u8>, AccountError> {
    if bundle.len() > MAX_COLLECTION_ITEMS {
        return Err(AccountError::Crypto(
            "session bundle has too many keys".to_owned(),
        ));
    }
    let mut output = Vec::new();
    put_u32(&mut output, checked_u32(bundle.len())?);
    for (key, value) in bundle {
        put_string(&mut output, key)?;
        match value {
            AccountValue::Null => output.push(0),
            AccountValue::String(value) => {
                output.push(1);
                put_string(&mut output, value)?;
            }
            AccountValue::I64(value) => {
                output.push(2);
                output.extend_from_slice(&value.to_le_bytes());
            }
            AccountValue::Bool(value) => {
                output.push(3);
                output.push(u8::from(*value));
            }
            AccountValue::Bytes(value) => {
                output.push(4);
                put_bytes(&mut output, value)?;
            }
            AccountValue::StringArray(values) => {
                output.push(5);
                put_strings(&mut output, values)?;
            }
            AccountValue::Account(account) => {
                output.push(6);
                put_account(&mut output, account)?;
            }
            AccountValue::Accounts(accounts) => {
                output.push(7);
                put_u32(&mut output, checked_u32(accounts.len())?);
                for account in accounts {
                    put_account(&mut output, account)?;
                }
            }
        }
        if output.len() > MAX_SESSION_BYTES {
            return Err(AccountError::Crypto(
                "session bundle is too large".to_owned(),
            ));
        }
    }
    Ok(output)
}

fn decode_bundle(bytes: &[u8]) -> Result<AccountBundle, AccountError> {
    if bytes.len() > MAX_SESSION_BYTES {
        return Err(AccountError::Crypto(
            "decrypted session bundle is too large".to_owned(),
        ));
    }
    let mut cursor = Cursor::new(bytes);
    let count = cursor.count()?;
    let mut bundle = BTreeMap::new();
    for _ in 0..count {
        let key = cursor.string()?;
        let tag = cursor.byte()?;
        let value = match tag {
            0 => AccountValue::Null,
            1 => AccountValue::String(cursor.string()?),
            2 => AccountValue::I64(cursor.i64()?),
            3 => AccountValue::Bool(match cursor.byte()? {
                0 => false,
                1 => true,
                other => {
                    return Err(AccountError::Crypto(format!(
                        "invalid session boolean {other}"
                    )))
                }
            }),
            4 => AccountValue::Bytes(cursor.length_prefixed_bytes()?.to_vec()),
            5 => AccountValue::StringArray(cursor.strings()?),
            6 => AccountValue::Account(cursor.account()?),
            7 => {
                let count = cursor.count()?;
                let mut accounts = Vec::with_capacity(count);
                for _ in 0..count {
                    accounts.push(cursor.account()?);
                }
                AccountValue::Accounts(accounts)
            }
            other => {
                return Err(AccountError::Crypto(format!(
                    "unknown session value tag {other}"
                )))
            }
        };
        bundle.insert(key, value);
    }
    if cursor.remaining() != 0 {
        return Err(AccountError::Crypto(
            "trailing bytes in session bundle".to_owned(),
        ));
    }
    Ok(bundle)
}

fn put_account(output: &mut Vec<u8>, account: &Account) -> Result<(), AccountError> {
    put_string(output, &account.name)?;
    put_string(output, &account.account_type)?;
    match &account.access_id {
        Some(access_id) => {
            output.push(1);
            put_string(output, access_id)?;
        }
        None => output.push(0),
    }
    Ok(())
}

fn put_strings(output: &mut Vec<u8>, values: &[String]) -> Result<(), AccountError> {
    put_u32(output, checked_u32(values.len())?);
    for value in values {
        put_string(output, value)?;
    }
    Ok(())
}

fn put_string(output: &mut Vec<u8>, value: &str) -> Result<(), AccountError> {
    put_bytes(output, value.as_bytes())
}

fn put_bytes(output: &mut Vec<u8>, value: &[u8]) -> Result<(), AccountError> {
    put_u32(output, checked_u32(value.len())?);
    output.extend_from_slice(value);
    Ok(())
}

fn put_u32(output: &mut Vec<u8>, value: u32) {
    output.extend_from_slice(&value.to_le_bytes());
}

fn checked_u32(value: usize) -> Result<u32, AccountError> {
    u32::try_from(value)
        .map_err(|_| AccountError::Crypto(format!("session length {value} exceeds wire range")))
}

struct Cursor<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.offset)
    }

    fn byte(&mut self) -> Result<u8, AccountError> {
        Ok(self.bytes(1)?[0])
    }

    fn u32(&mut self) -> Result<u32, AccountError> {
        let bytes: [u8; 4] = self
            .bytes(4)?
            .try_into()
            .map_err(|_| AccountError::Crypto("truncated session integer".to_owned()))?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn i64(&mut self) -> Result<i64, AccountError> {
        let bytes: [u8; 8] = self
            .bytes(8)?
            .try_into()
            .map_err(|_| AccountError::Crypto("truncated session integer".to_owned()))?;
        Ok(i64::from_le_bytes(bytes))
    }

    fn count(&mut self) -> Result<usize, AccountError> {
        let count = self.u32()? as usize;
        if count > MAX_COLLECTION_ITEMS {
            Err(AccountError::Crypto(format!(
                "session collection count {count} is too large"
            )))
        } else {
            Ok(count)
        }
    }

    fn length_prefixed_bytes(&mut self) -> Result<&'a [u8], AccountError> {
        let length = self.u32()? as usize;
        if length > MAX_SESSION_BYTES {
            return Err(AccountError::Crypto(format!(
                "session byte field length {length} is too large"
            )));
        }
        self.bytes(length)
    }

    fn string(&mut self) -> Result<String, AccountError> {
        let value = self.length_prefixed_bytes()?;
        String::from_utf8(value.to_vec())
            .map_err(|error| AccountError::Crypto(format!("invalid session UTF-8: {error}")))
    }

    fn strings(&mut self) -> Result<Vec<String>, AccountError> {
        let count = self.count()?;
        let mut values = Vec::with_capacity(count);
        for _ in 0..count {
            values.push(self.string()?);
        }
        Ok(values)
    }

    fn account(&mut self) -> Result<Account, AccountError> {
        let name = self.string()?;
        let account_type = self.string()?;
        let access_id = match self.byte()? {
            0 => None,
            1 => Some(self.string()?),
            other => {
                return Err(AccountError::Crypto(format!(
                    "invalid optional access-id tag {other}"
                )))
            }
        };
        let account = Account {
            name,
            account_type,
            access_id,
        };
        account.validate()?;
        Ok(account)
    }

    fn bytes(&mut self, length: usize) -> Result<&'a [u8], AccountError> {
        let end = self
            .offset
            .checked_add(length)
            .filter(|end| *end <= self.bytes.len())
            .ok_or_else(|| AccountError::Crypto("truncated session bundle".to_owned()))?;
        let value = &self.bytes[self.offset..end];
        self.offset = end;
        Ok(value)
    }
}

fn constant_time_equal(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.iter()
        .zip(right)
        .fold(0_u8, |difference, (left, right)| {
            difference | (left ^ right)
        })
        == 0
}

fn crypto_error(error: openssl::error::ErrorStack) -> AccountError {
    AccountError::Crypto(error.to_string())
}
