// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 App Integrity binary rule and indexing codecs.
//!
//! `rules` and `indexing` intentionally use the existing Java service's bit layout so persisted
//! data survives a language transition and recovery can validate complete candidates before
//! publishing one.

use super::model::{uppercase_hex, EFFECT_DENY, EFFECT_FORCE_ALLOW};
use super::model::{
    AppInstallMetadata, AtomicKey, Connector, Formula, Operator, Rule, RuleEffect,
    KEY_APP_CERTIFICATE, KEY_APP_CERTIFICATE_LINEAGE, KEY_INSTALLER_CERTIFICATE,
    KEY_INSTALLER_NAME, KEY_PACKAGE_NAME, KEY_PRE_INSTALLED, KEY_STAMP_CERTIFICATE_HASH,
    KEY_STAMP_TRUSTED, KEY_VERSION_CODE, MAX_FORMULA_DEPTH, MAX_FORMULA_NODES, MAX_RULES,
};
use std::cmp::Ordering;

const FORMAT_VERSION: u8 = 1;
const ATOMIC_FORMULA_START: u64 = 0;
const COMPOUND_FORMULA_START: u64 = 1;
const COMPOUND_FORMULA_END: u64 = 2;
const INSTALLER_ALLOWED_BY_MANIFEST_START: u64 = 3;
const INDEXING_BLOCK_SIZE: usize = 50;
const START_KEY: &str = "START_KEY";
const END_KEY: &str = "END_KEY";
const MAX_INDEXED_RULES: usize = 100_000;
const MAX_UNINDEXED_RULES: usize = 1_000;

#[derive(Clone, Debug)]
pub struct Indexing {
    package_name: IndexGroup,
    app_certificate: IndexGroup,
    unindexed: IndexGroup,
}

#[derive(Clone, Debug)]
struct IndexGroup {
    entries: Vec<(String, i32)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Bucket {
    PackageName,
    AppCertificate,
    Unindexed,
}

/// Produces byte-for-byte compatible logical `rules` and `indexing` files.  The byte stream is
/// intentionally not a generic serialization format: the Java reader begins with one format byte
/// and each rule is independently zero-padded to a byte boundary.
pub fn serialize(rules: &[Rule]) -> Result<(Vec<u8>, Vec<u8>), String> {
    if rules.len() > MAX_RULES {
        return Err(format!("too many integrity rules: {}", rules.len()));
    }
    let mut package = Vec::<(String, Vec<Rule>)>::new();
    let mut certificate = Vec::<(String, Vec<Rule>)>::new();
    let mut unindexed = Vec::<(String, Vec<Rule>)>::new();
    for rule in rules {
        rule.formula.validate_tree()?;
        let (bucket, key) = indexing_details(&rule.formula);
        let target = match bucket {
            Bucket::PackageName => &mut package,
            Bucket::AppCertificate => &mut certificate,
            Bucket::Unindexed => &mut unindexed,
        };
        if let Some((_, values)) = target.iter_mut().find(|(candidate, _)| candidate == &key) {
            values.push(rule.clone());
        } else {
            target.push((key, vec![rule.clone()]));
        }
    }
    verify_bucket_size(&package, MAX_INDEXED_RULES)?;
    verify_bucket_size(&certificate, MAX_INDEXED_RULES)?;
    verify_bucket_size(&unindexed, MAX_UNINDEXED_RULES)?;

    let mut rules_writer = BitWriter::new();
    rules_writer.write_bits(8, FORMAT_VERSION.into())?;
    let package_indexes = serialize_rule_group(&mut package, &mut rules_writer)?;
    let certificate_indexes = serialize_rule_group(&mut certificate, &mut rules_writer)?;
    let unindexed_indexes = serialize_rule_group(&mut unindexed, &mut rules_writer)?;
    let rules_bytes = rules_writer.into_bytes();

    let mut index_writer = BitWriter::new();
    serialize_index_group(&package_indexes, true, &mut index_writer)?;
    serialize_index_group(&certificate_indexes, true, &mut index_writer)?;
    serialize_index_group(&unindexed_indexes, false, &mut index_writer)?;
    index_writer.align_zero();
    Ok((rules_bytes, index_writer.into_bytes()))
}

pub fn parse_all(rules_bytes: &[u8]) -> Result<Vec<Rule>, String> {
    if rules_bytes.is_empty() {
        return Err("integrity rules file has no format byte".to_owned());
    }
    // The API 34 Java parser deliberately skips, rather than gates on, the format byte.
    parse_rules_range(rules_bytes, 1, rules_bytes.len())
}

pub fn parse_indexing(index_bytes: &[u8]) -> Result<Indexing, String> {
    let mut reader = BitReader::new(index_bytes);
    let package_name = parse_index_group(&mut reader)?;
    let app_certificate = parse_index_group(&mut reader)?;
    let unindexed = parse_index_group(&mut reader)?;
    if reader.remaining_bits() != 0 && !reader.remaining_are_zero() {
        return Err("trailing non-padding data in integrity indexing file".to_owned());
    }
    Ok(Indexing {
        package_name,
        app_certificate,
        unindexed,
    })
}

pub fn parse_for_metadata(
    rules_bytes: &[u8],
    indexing: &Indexing,
    metadata: &AppInstallMetadata,
) -> Result<Vec<Rule>, String> {
    if rules_bytes.is_empty() {
        return Err("integrity rules file has no format byte".to_owned());
    }
    // A rules generation is accepted only when all three index groups partition the same byte
    // stream.  This prevents a damaged (but superficially parseable) index from selecting an
    // arbitrary subset of otherwise valid rules.
    indexing.validate_against(rules_bytes)?;
    let mut ranges = vec![indexing.package_name.range_for(&metadata.package_name)?];
    for certificate in &metadata.app_certificates {
        ranges.push(indexing.app_certificate.range_for(certificate)?);
    }
    ranges.push(indexing.unindexed.full_range()?);
    let mut rules = Vec::new();
    for (start, end) in ranges {
        if start < 1 || end < start || end > rules_bytes.len() {
            return Err("integrity index points outside the rules file".to_owned());
        }
        let mut parsed = parse_rules_range(rules_bytes, start, end)?;
        rules.append(&mut parsed);
        if rules.len() > MAX_RULES {
            return Err("integrity index expands beyond rule limit".to_owned());
        }
    }
    Ok(rules)
}

impl Indexing {
    pub fn validate_against(&self, rules_bytes: &[u8]) -> Result<(), String> {
        let package = self.package_name.validate_against(rules_bytes)?;
        let certificate = self.app_certificate.validate_against(rules_bytes)?;
        let unindexed = self.unindexed.validate_against(rules_bytes)?;

        // RuleBinarySerializer writes each bucket consecutively after the one-byte format
        // marker.  Require the same complete partition before treating a persisted generation
        // as recoverable; otherwise an index could skip or duplicate a block during evaluation.
        if package.0 != 1
            || package.1 != certificate.0
            || certificate.1 != unindexed.0
            || unindexed.1 != rules_bytes.len()
        {
            return Err("integrity index groups do not partition the rules file".to_owned());
        }
        Ok(())
    }
}

impl IndexGroup {
    fn full_range(&self) -> Result<(usize, usize), String> {
        if self.entries.len() < 2
            || self.entries.first().map(|(key, _)| key.as_str()) != Some(START_KEY)
            || self.entries.last().map(|(key, _)| key.as_str()) != Some(END_KEY)
        {
            return Err("integrity indexing group is corrupt".to_owned());
        }
        let start = self.entries[0].1;
        let end = self.entries[self.entries.len() - 1].1;
        let start = usize::try_from(start).map_err(|_| "negative integrity indexing start")?;
        let end = usize::try_from(end).map_err(|_| "negative integrity indexing end")?;
        Ok((start, end))
    }

    fn range_for(&self, key: &str) -> Result<(usize, usize), String> {
        self.full_range()?;
        let mut start = 0usize;
        let mut end = self.entries.len() - 1;
        // This is the same midpoint walk as RuleIndexingController.  Start/end sentinels are
        // retained as insertion-order boundaries rather than sorted as ordinary strings.
        while end - start > 1 {
            let middle = start + (end - start) / 2;
            if java_string_cmp(key, &self.entries[middle].0) != Ordering::Less {
                start = middle;
            } else {
                end = middle;
            }
        }
        let start = usize::try_from(self.entries[start].1)
            .map_err(|_| "negative integrity indexing start")?;
        let end =
            usize::try_from(self.entries[end].1).map_err(|_| "negative integrity indexing end")?;
        Ok((start, end))
    }

    fn validate_against(&self, rules_bytes: &[u8]) -> Result<(usize, usize), String> {
        let (start, end) = self.full_range()?;
        if start < 1 || end < start || end > rules_bytes.len() {
            return Err("integrity index range is outside rules data".to_owned());
        }

        let mut previous_offset = None;
        for (_, offset) in &self.entries {
            let offset = usize::try_from(*offset)
                .map_err(|_| "negative integrity indexing offset".to_owned())?;
            if offset < 1 || offset > rules_bytes.len() {
                return Err("integrity indexing offset is outside rules data".to_owned());
            }
            if previous_offset.map_or(false, |previous| offset < previous) {
                return Err("integrity indexing offsets are not monotonic".to_owned());
            }
            previous_offset = Some(offset);
        }

        // Sentinels stay at the two ends of a LinkedHashMap; only real block keys participate
        // in Java String.compareTo ordering.
        for pair in self.entries[1..self.entries.len() - 1].windows(2) {
            if java_string_cmp(&pair[0].0, &pair[1].0) != Ordering::Less {
                return Err("integrity indexing keys are not strictly sorted".to_owned());
            }
        }
        Ok((start, end))
    }
}

fn verify_bucket_size(bucket: &[(String, Vec<Rule>)], limit: usize) -> Result<(), String> {
    let count = bucket.iter().map(|(_, rules)| rules.len()).sum::<usize>();
    if count > limit {
        Err(format!(
            "too many integrity rules in indexing bucket: {count}; limit {limit}"
        ))
    } else {
        Ok(())
    }
}

fn indexing_details(formula: &Formula) -> (Bucket, String) {
    match formula {
        Formula::String { key, value, .. } => match key {
            AtomicKey::PackageName => (Bucket::PackageName, value.clone()),
            AtomicKey::AppCertificate => (Bucket::AppCertificate, value.clone()),
            _ => (Bucket::Unindexed, "N/A".to_owned()),
        },
        Formula::Compound {
            connector,
            formulas,
        } if matches!(connector, Connector::And | Connector::Or) => {
            let details = formulas.iter().map(indexing_details);
            let children = details.collect::<Vec<_>>();
            children
                .iter()
                .find(|(bucket, _)| *bucket == Bucket::PackageName)
                .cloned()
                .or_else(|| {
                    children
                        .iter()
                        .find(|(bucket, _)| *bucket == Bucket::AppCertificate)
                        .cloned()
                })
                .unwrap_or((Bucket::Unindexed, "N/A".to_owned()))
        }
        _ => (Bucket::Unindexed, "N/A".to_owned()),
    }
}

fn serialize_rule_group(
    groups: &mut [(String, Vec<Rule>)],
    writer: &mut BitWriter,
) -> Result<Vec<(String, i32)>, String> {
    groups.sort_by(|left, right| java_string_cmp(&left.0, &right.0));
    let mut indexes = vec![(START_KEY.to_owned(), offset_i32(writer.byte_len())?)];
    let mut block_count = 0usize;
    for (key, group_rules) in groups {
        if block_count >= INDEXING_BLOCK_SIZE {
            indexes.push((key.clone(), offset_i32(writer.byte_len())?));
            block_count = 0;
        }
        for rule in group_rules {
            serialize_rule(rule, writer)?;
            writer.align_zero();
            block_count += 1;
        }
    }
    indexes.push((END_KEY.to_owned(), offset_i32(writer.byte_len())?));
    Ok(indexes)
}

fn serialize_rule(rule: &Rule, writer: &mut BitWriter) -> Result<(), String> {
    writer.write_bit(true);
    serialize_formula(&rule.formula, writer)?;
    let effect = match rule.effect {
        RuleEffect::Deny => EFFECT_DENY,
        RuleEffect::ForceAllow => EFFECT_FORCE_ALLOW,
    };
    writer.write_bits(3, effect as u64)?;
    writer.write_bit(true);
    Ok(())
}

fn serialize_formula(formula: &Formula, writer: &mut BitWriter) -> Result<(), String> {
    match formula {
        Formula::Compound {
            connector,
            formulas,
        } => {
            writer.write_bits(3, COMPOUND_FORMULA_START)?;
            writer.write_bits(2, connector.wire() as u64)?;
            for child in formulas {
                serialize_formula(child, writer)?;
            }
            writer.write_bits(3, COMPOUND_FORMULA_END)
        }
        Formula::String {
            key,
            value,
            is_hashed,
        } => {
            writer.write_bits(3, ATOMIC_FORMULA_START)?;
            writer.write_bits(4, key.wire() as u64)?;
            writer.write_bits(3, 0)?;
            serialize_string(value, *is_hashed, writer)
        }
        Formula::Long {
            key,
            operator,
            value,
        } => {
            writer.write_bits(3, ATOMIC_FORMULA_START)?;
            writer.write_bits(4, key.wire() as u64)?;
            writer.write_bits(3, operator.wire() as u64)?;
            let unsigned = *value as u64;
            writer.write_bits(32, unsigned >> 32)?;
            writer.write_bits(32, unsigned & 0xffff_ffff)
        }
        Formula::Boolean { key, value } => {
            writer.write_bits(3, ATOMIC_FORMULA_START)?;
            writer.write_bits(4, key.wire() as u64)?;
            writer.write_bits(3, 0)?;
            writer.write_bit(*value);
            Ok(())
        }
        Formula::InstallerAllowedByManifest => {
            writer.write_bits(3, INSTALLER_ALLOWED_BY_MANIFEST_START)
        }
    }
}

fn serialize_index_group(
    indexes: &[(String, i32)],
    indexed: bool,
    writer: &mut BitWriter,
) -> Result<(), String> {
    if indexes.len() < 2
        || indexes.first().map(|(key, _)| key.as_str()) != Some(START_KEY)
        || indexes.last().map(|(key, _)| key.as_str()) != Some(END_KEY)
    {
        return Err("attempted to serialize malformed integrity index group".to_owned());
    }
    serialize_string(START_KEY, false, writer)?;
    serialize_i32(indexes[0].1, writer)?;
    if indexed {
        for (key, offset) in &indexes[1..indexes.len() - 1] {
            serialize_string(key, false, writer)?;
            serialize_i32(*offset, writer)?;
        }
    }
    let (_, end) = indexes.last().expect("validated index group");
    serialize_string(END_KEY, false, writer)?;
    serialize_i32(*end, writer)
}

fn serialize_string(value: &str, hashed: bool, writer: &mut BitWriter) -> Result<(), String> {
    let bytes = if hashed {
        decode_hex(value)?
    } else {
        value.as_bytes().to_vec()
    };
    let length = u8::try_from(bytes.len())
        .map_err(|_| "integrity serialized string exceeds 255 bytes".to_owned())?;
    writer.write_bit(hashed);
    writer.write_bits(8, length.into())?;
    for byte in bytes {
        writer.write_bits(8, byte.into())?;
    }
    Ok(())
}

fn serialize_i32(value: i32, writer: &mut BitWriter) -> Result<(), String> {
    writer.write_bits(32, value as u32 as u64)
}

fn parse_rules_range(bytes: &[u8], start: usize, end: usize) -> Result<Vec<Rule>, String> {
    if start > end || end > bytes.len() {
        return Err("invalid integrity rule parsing range".to_owned());
    }
    let mut reader = BitReader::new(&bytes[start..end]);
    let mut rules = Vec::new();
    while reader.remaining_bits() > 0 {
        if reader.read_bits(1)? == 1 {
            let mut formula_nodes = 0usize;
            let formula = parse_formula(&mut reader, 0, &mut formula_nodes)?.ok_or_else(|| {
                "integrity rule cannot start with a compound terminator".to_owned()
            })?;
            let effect = RuleEffect::from_wire(reader.read_bits(3)? as i32)?;
            if reader.read_bits(1)? != 1 {
                return Err("integrity rule does not end with a signal bit".to_owned());
            }
            rules.push(Rule { formula, effect });
            if rules.len() > MAX_RULES {
                return Err("too many integrity rules in persisted data".to_owned());
            }
        }
    }
    Ok(rules)
}

fn parse_formula(
    reader: &mut BitReader<'_>,
    depth: usize,
    nodes: &mut usize,
) -> Result<Option<Formula>, String> {
    let separator = reader.read_bits(3)?;
    if separator == COMPOUND_FORMULA_END {
        return Ok(None);
    }
    if depth >= MAX_FORMULA_DEPTH {
        return Err("persisted integrity formula is too deeply nested".to_owned());
    }
    *nodes = nodes
        .checked_add(1)
        .ok_or_else(|| "persisted integrity formula node count overflow".to_owned())?;
    if *nodes > MAX_FORMULA_NODES {
        return Err("persisted integrity formula has too many nodes".to_owned());
    }
    match separator {
        ATOMIC_FORMULA_START => parse_atomic_formula(reader).map(Some),
        COMPOUND_FORMULA_START => {
            let connector = Connector::from_wire(reader.read_bits(2)? as i32)?;
            let mut formulas = Vec::new();
            while let Some(formula) = parse_formula(reader, depth + 1, nodes)? {
                formulas.push(formula);
            }
            if !match connector {
                Connector::And | Connector::Or => formulas.len() >= 2,
                Connector::Not => formulas.len() == 1,
            } {
                return Err("persisted compound integrity formula has invalid arity".to_owned());
            }
            Ok(Some(Formula::Compound {
                connector,
                formulas,
            }))
        }
        INSTALLER_ALLOWED_BY_MANIFEST_START => Ok(Some(Formula::InstallerAllowedByManifest)),
        separator => Err(format!("unknown integrity formula separator {separator}")),
    }
}

fn parse_atomic_formula(reader: &mut BitReader<'_>) -> Result<Formula, String> {
    let key = AtomicKey::from_wire(reader.read_bits(4)? as i32)?;
    let operator = reader.read_bits(3)? as i32;
    match key.wire() {
        KEY_PACKAGE_NAME
        | KEY_APP_CERTIFICATE
        | KEY_INSTALLER_NAME
        | KEY_INSTALLER_CERTIFICATE
        | KEY_STAMP_CERTIFICATE_HASH
        | KEY_APP_CERTIFICATE_LINEAGE => {
            let is_hashed = reader.read_bits(1)? == 1;
            let size = reader.read_bits(8)? as usize;
            let mut bytes = Vec::with_capacity(size);
            for _ in 0..size {
                bytes.push(reader.read_bits(8)? as u8);
            }
            let value = if is_hashed {
                uppercase_hex(&bytes)
            } else {
                // API 34's BinaryFileOperations reads each serialized UTF-8 byte through
                // `(char) getNext(8)`, rather than decoding UTF-8. Preserve that legacy wire
                // behavior so rules written by either implementation compare identically.
                bytes.iter().map(|byte| char::from(*byte)).collect()
            };
            Ok(Formula::String {
                key,
                value,
                is_hashed,
            })
        }
        KEY_VERSION_CODE => {
            // Keep RuleBinaryParser's historical signed-int widening behavior exactly. It reads
            // each 32-bit half through `getIntValue()` before assigning to `long`, so a negative
            // low half sign-extends before the OR.
            let high = reader.read_bits(32)? as u32 as i32 as i64;
            let low = reader.read_bits(32)? as u32 as i32 as i64;
            let value = (high << 32) | low;
            Ok(Formula::Long {
                key,
                operator: Operator::from_wire(operator)?,
                value,
            })
        }
        KEY_PRE_INSTALLED | KEY_STAMP_TRUSTED => Ok(Formula::Boolean {
            key,
            value: reader.read_bits(1)? == 1,
        }),
        _ => Err("atomic key cannot occur in persisted integrity data".to_owned()),
    }
}

fn parse_index_group(reader: &mut BitReader<'_>) -> Result<IndexGroup, String> {
    let mut entries = Vec::new();
    loop {
        let key = parse_string(reader)?;
        let value = reader.read_bits(32)? as u32 as i32;
        let end = key == END_KEY;
        entries.push((key, value));
        if end {
            break;
        }
        if entries.len() > MAX_RULES + 2 {
            return Err("integrity indexing group is unreasonably large".to_owned());
        }
    }
    if entries.len() < 2
        || entries.first().map(|(key, _)| key.as_str()) != Some(START_KEY)
        || entries.last().map(|(key, _)| key.as_str()) != Some(END_KEY)
    {
        return Err("integrity indexing group is corrupt".to_owned());
    }
    Ok(IndexGroup { entries })
}

fn parse_string(reader: &mut BitReader<'_>) -> Result<String, String> {
    let hashed = reader.read_bits(1)? == 1;
    let size = reader.read_bits(8)? as usize;
    let mut bytes = Vec::with_capacity(size);
    for _ in 0..size {
        bytes.push(reader.read_bits(8)? as u8);
    }
    if hashed {
        Ok(uppercase_hex(&bytes))
    } else {
        Ok(bytes.iter().map(|byte| char::from(*byte)).collect())
    }
}

fn offset_i32(offset: usize) -> Result<i32, String> {
    i32::try_from(offset).map_err(|_| "integrity rules file is larger than 2 GiB".to_owned())
}

fn decode_hex(value: &str) -> Result<Vec<u8>, String> {
    if value.len() % 2 != 0 {
        return Err("hashed integrity string has an odd hexadecimal length".to_owned());
    }
    value
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            let high = hex_digit(pair[0])?;
            let low = hex_digit(pair[1])?;
            Ok((high << 4) | low)
        })
        .collect()
}

fn hex_digit(value: u8) -> Result<u8, String> {
    match value {
        b'0'..=b'9' => Ok(value - b'0'),
        b'a'..=b'f' => Ok(value - b'a' + 10),
        b'A'..=b'F' => Ok(value - b'A' + 10),
        _ => Err("hashed integrity string is not hexadecimal".to_owned()),
    }
}

/// `String.compareTo` compares UTF-16 code units.  Rust's scalar-value ordering differs for
/// non-BMP characters, so the index order deliberately follows Java rather than `Ord for str`.
fn java_string_cmp(left: &str, right: &str) -> Ordering {
    let mut left = left.encode_utf16();
    let mut right = right.encode_utf16();
    loop {
        match (left.next(), right.next()) {
            (Some(a), Some(b)) => match a.cmp(&b) {
                Ordering::Equal => continue,
                result => return result,
            },
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (None, None) => return Ordering::Equal,
        }
    }
}

struct BitWriter {
    bytes: Vec<u8>,
    bits: usize,
}

impl BitWriter {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            bits: 0,
        }
    }

    fn byte_len(&self) -> usize {
        self.bytes.len()
    }

    fn write_bit(&mut self, value: bool) {
        if self.bits % 8 == 0 {
            self.bytes.push(0);
        }
        if value {
            let bit = 7 - (self.bits % 8);
            let last = self.bytes.len() - 1;
            self.bytes[last] |= 1 << bit;
        }
        self.bits += 1;
    }

    fn write_bits(&mut self, count: usize, value: u64) -> Result<(), String> {
        if count > 64 {
            return Err("integrity bit writer received an oversized field".to_owned());
        }
        for shift in (0..count).rev() {
            self.write_bit((value & (1_u64 << shift)) != 0);
        }
        Ok(())
    }

    fn align_zero(&mut self) {
        let remainder = self.bits % 8;
        if remainder != 0 {
            self.bits += 8 - remainder;
        }
    }

    fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

struct BitReader<'a> {
    bytes: &'a [u8],
    bits: usize,
}

impl<'a> BitReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, bits: 0 }
    }

    fn remaining_bits(&self) -> usize {
        self.bytes.len() * 8 - self.bits
    }

    fn remaining_are_zero(&self) -> bool {
        let mut copy = Self {
            bytes: self.bytes,
            bits: self.bits,
        };
        while copy.remaining_bits() > 0 {
            match copy.read_bits(1) {
                Ok(0) => {}
                _ => return false,
            }
        }
        true
    }

    fn read_bits(&mut self, count: usize) -> Result<u64, String> {
        if count > 64 || count > self.remaining_bits() {
            return Err("truncated integrity binary field".to_owned());
        }
        let mut value = 0_u64;
        for _ in 0..count {
            let byte = self.bytes[self.bits / 8];
            let bit = (byte >> (7 - (self.bits % 8))) & 1;
            value = (value << 1) | u64::from(bit);
            self.bits += 1;
        }
        Ok(value)
    }
}
