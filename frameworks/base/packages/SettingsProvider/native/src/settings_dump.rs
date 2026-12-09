// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 SettingsProvider text and proto dumps from the live owner authority.

use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, Write};
use std::mem::ManuallyDrop;
use std::os::fd::FromRawFd;

struct SettingFieldMapping {
    name: &'static str,
    parents: &'static [u32],
    field: u32,
    prefix: bool,
}

include!("settings_proto_mapping.rs");

const MEMORY_INT_ARRAY_MAX_SIZE: u32 = 1_024;

extern "C" {
    fn native_settings_provider_format_time(
        timestamp_millis: i64,
        output: *mut u8,
        output_size: usize,
    ) -> usize;
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum DumpTable {
    Config,
    Global,
    Secure,
    System,
}

struct TableRef<'a> {
    table: DumpTable,
    user_id: u32,
    path: &'a Path,
    state: &'a DocumentState,
}

impl NativeSettingsProvider {
    /// Verifies that the raw service can reach the same restored authority used by the provider.
    pub fn ensure_settings_dump_ready(&self) -> Result<(), SettingsReadError> {
        let authority = lock_authority(&self.authority)?;
        if authority.lifecycle == ProviderLifecycle::Detached
            || !authority.documents.contains_key(&self.config_file())
            || !authority.documents.contains_key(&self.global_file())
        {
            return Err(SettingsReadError::ProviderUnavailable);
        }
        Ok(())
    }

    /// Writes `SettingsProvider.dumpInternal` text from one authority-lock cut.
    pub fn dump_settings_text(&self, output_fd: i32) -> Result<(), SettingsReadError> {
        let authority = lock_authority(&self.authority)?;
        require_dump_live(&authority)?;
        let tables = collect_tables(self, &authority);
        let mut output = borrowed_file(output_fd);
        let mut users = BTreeSet::new();
        users.insert(0);
        users.extend(tables.iter().map(|table| table.user_id));
        for user_id in users {
            if user_id == 0 {
                dump_text_table(&mut output, "CONFIG", table(&tables, DumpTable::Config, 0))?;
                dump_text_table(&mut output, "GLOBAL", table(&tables, DumpTable::Global, 0))?;
            }
            dump_text_table(
                &mut output,
                "SECURE",
                table(&tables, DumpTable::Secure, user_id),
            )?;
            dump_text_table(
                &mut output,
                "SYSTEM",
                table(&tables, DumpTable::System, user_id),
            )?;
        }
        dump_text_generations(&mut output, &authority, self.max_generation_backing_stores)?;
        output.flush().map_err(|source| dump_io(output_fd, source))
    }

    /// Writes API-34 `SettingsServiceDumpProto` bytes from the formal owner-local schema map.
    pub fn dump_settings_proto(&self, output_fd: i32) -> Result<(), SettingsReadError> {
        let authority = lock_authority(&self.authority)?;
        require_dump_live(&authority)?;
        let tables = collect_tables(self, &authority);
        let mut root = ProtoWriter::default();
        if let Some(config) = table(&tables, DumpTable::Config, 0) {
            root.message(
                proto_field::SETTINGSSERVICEDUMPPROTO_CONFIG_SETTINGS,
                |proto| dump_proto_config(proto, config),
            )?;
        }
        if let Some(global) = table(&tables, DumpTable::Global, 0) {
            root.message(
                proto_field::SETTINGSSERVICEDUMPPROTO_GLOBAL_SETTINGS,
                |proto| {
                    dump_proto_table(
                        proto,
                        global,
                        proto_field::GLOBALSETTINGSPROTO_HISTORICAL_OPERATIONS,
                        GLOBAL_SETTING_FIELDS,
                    )
                },
            )?;
        }
        let mut users = BTreeSet::new();
        users.insert(0);
        users.extend(tables.iter().map(|table| table.user_id));
        for user_id in users {
            root.message(
                proto_field::SETTINGSSERVICEDUMPPROTO_USER_SETTINGS,
                |proto| {
                    proto.int32(proto_field::USERSETTINGSPROTO_USER_ID, user_id as i32);
                    if let Some(secure) = table(&tables, DumpTable::Secure, user_id) {
                        proto.message(proto_field::USERSETTINGSPROTO_SECURE_SETTINGS, |proto| {
                            dump_proto_table(
                                proto,
                                secure,
                                proto_field::SECURESETTINGSPROTO_HISTORICAL_OPERATIONS,
                                SECURE_SETTING_FIELDS,
                            )
                        })?;
                    }
                    if let Some(system) = table(&tables, DumpTable::System, user_id) {
                        proto.message(proto_field::USERSETTINGSPROTO_SYSTEM_SETTINGS, |proto| {
                            dump_proto_table(
                                proto,
                                system,
                                proto_field::SYSTEMSETTINGSPROTO_HISTORICAL_OPERATIONS,
                                SYSTEM_SETTING_FIELDS,
                            )
                        })?;
                    }
                    Ok(())
                },
            )?;
        }
        root.message(
            proto_field::SETTINGSSERVICEDUMPPROTO_GENERATION_REGISTRY,
            |proto| dump_proto_generations(proto, &authority, self.max_generation_backing_stores),
        )?;
        let mut output = borrowed_file(output_fd);
        output
            .write_all(&root.bytes)
            .and_then(|()| output.flush())
            .map_err(|source| dump_io(output_fd, source))
    }
}

fn require_dump_live(authority: &AuthorityState) -> Result<(), SettingsReadError> {
    if authority.lifecycle == ProviderLifecycle::Detached {
        Err(SettingsReadError::ProviderUnavailable)
    } else {
        Ok(())
    }
}

fn collect_tables<'a>(
    provider: &NativeSettingsProvider,
    authority: &'a AuthorityState,
) -> Vec<TableRef<'a>> {
    let mut tables = Vec::new();
    for (path, state) in &authority.documents {
        let table = if *path == provider.config_file() {
            Some((DumpTable::Config, 0))
        } else if *path == provider.global_file() {
            Some((DumpTable::Global, 0))
        } else {
            let user_id = path
                .parent()
                .and_then(Path::file_name)
                .and_then(|user| user.to_str())
                .and_then(|user| user.parse::<u32>().ok());
            match (path.file_name().and_then(|name| name.to_str()), user_id) {
                (Some(SETTINGS_FILE_SECURE), Some(user_id)) => Some((DumpTable::Secure, user_id)),
                (Some(SETTINGS_FILE_SYSTEM), Some(user_id)) => Some((DumpTable::System, user_id)),
                _ => None,
            }
        };
        if let Some((table, user_id)) = table {
            tables.push(TableRef {
                table,
                user_id,
                path,
                state,
            });
        }
    }
    tables.sort_by_key(|table| (table.user_id, table.table));
    tables
}

fn table<'a, 'b>(
    tables: &'a [TableRef<'b>],
    kind: DumpTable,
    user_id: u32,
) -> Option<&'a TableRef<'b>> {
    tables
        .iter()
        .find(|table| table.table == kind && table.user_id == user_id)
}

fn dump_text_table(
    output: &mut File,
    title: &str,
    table: Option<&TableRef<'_>>,
) -> Result<(), SettingsReadError> {
    let user_id = table.map_or(0, |table| table.user_id);
    writeln!(output, "{title} SETTINGS (user {user_id})").map_err(|source| dump_io(-1, source))?;
    let Some(table) = table else {
        return Ok(());
    };
    writeln!(output, "version: {}", table.state.document.version)
        .map_err(|source| dump_io(-1, source))?;
    let mut settings: Vec<_> = table.state.document.settings.iter().enumerate().collect();
    settings.sort_by_key(|(index, setting)| (java_hash(&setting.name), *index));
    for (_, setting) in settings {
        write!(
            output,
            "_id:{} name:{} pkg:{} value:{}",
            setting.id,
            setting.name,
            setting.package_name,
            dump_nullable(setting.value.as_ref(), table.path, &setting.name)?
        )
        .map_err(|source| dump_io(-1, source))?;
        if let Some(default) = &setting.default_value {
            write!(
                output,
                " default:{} defaultSystemSet:{}",
                default.to_rust(table.path, &setting.name)?,
                setting.default_from_system
            )
            .map_err(|source| dump_io(-1, source))?;
        }
        if let Some(tag) = &setting.tag {
            write!(output, " tag:{}", tag.to_rust(table.path, &setting.name)?)
                .map_err(|source| dump_io(-1, source))?;
        }
        writeln!(output).map_err(|source| dump_io(-1, source))?;
    }
    writeln!(output).map_err(|source| dump_io(-1, source))?;
    if table.state.historical_operations.is_some() {
        writeln!(output, "Historical operations").map_err(|source| dump_io(-1, source))?;
        for operation in table.state.historical_operations_newest_first() {
            write!(
                output,
                "{} {}",
                format_timestamp(operation.timestamp_millis),
                operation.operation
            )
            .map_err(|source| dump_io(-1, source))?;
            if let Some(setting) = &operation.setting {
                write!(output, " {setting}").map_err(|source| dump_io(-1, source))?;
            }
            writeln!(output).map_err(|source| dump_io(-1, source))?;
        }
        writeln!(output).map_err(|source| dump_io(-1, source))?;
    }
    Ok(())
}

fn dump_text_generations(
    output: &mut File,
    authority: &AuthorityState,
    max_backing_stores: u32,
) -> Result<(), SettingsReadError> {
    let stores = generation_stores(authority);
    writeln!(output, "GENERATION REGISTRY").map_err(|source| dump_io(-1, source))?;
    writeln!(
        output,
        "Maximum number of backing stores:{max_backing_stores}"
    )
    .map_err(|source| dump_io(-1, source))?;
    writeln!(output, "Number of backing stores:{}", stores.len())
        .map_err(|source| dump_io(-1, source))?;
    for (key, entries) in stores {
        let kind = match key >> 28 {
            0 => "GLOBAL",
            1 => "SYSTEM",
            2 => "SECURE",
            4 => "CONFIG",
            _ => "UNKNOWN",
        };
        writeln!(
            output,
            "_Backing store for type:{kind} user:{} size:{} cachedEntries:{}",
            key & 0x0fff_ffff,
            entries.len(),
            entries.len()
        )
        .map_err(|source| dump_io(-1, source))?;
        for (name, generation) in entries {
            writeln!(output, "  setting: {name} generation:{generation}")
                .map_err(|source| dump_io(-1, source))?;
        }
    }
    Ok(())
}

fn dump_proto_config(
    proto: &mut ProtoWriter,
    table: &TableRef<'_>,
) -> Result<(), SettingsReadError> {
    dump_history(
        proto,
        proto_field::CONFIGSETTINGSPROTO_HISTORICAL_OPERATIONS,
        table.state,
    )?;
    let mut known = BTreeMap::new();
    for (namespace, field) in CONFIG_NAMESPACE_FIELDS {
        known.insert(*namespace, *field);
    }
    let mut extra: BTreeMap<&str, Vec<&SettingRecord>> = BTreeMap::new();
    let mut settings: Vec<_> = table.state.document.settings.iter().enumerate().collect();
    settings.sort_by_key(|(index, setting)| (java_hash(&setting.name), *index));
    for (_, setting) in settings {
        let Some((namespace, _)) = setting.name.split_once('/') else {
            continue;
        };
        if let Some(field) = known.get(namespace) {
            proto.message(*field, |proto| {
                dump_setting(proto, table, setting, &setting.name)
            })?;
        } else {
            extra.entry(namespace).or_default().push(setting);
        }
    }
    for (namespace, settings) in extra {
        proto.message(proto_field::CONFIGSETTINGSPROTO_EXTRA_NAMESPACES, |proto| {
            proto.string(
                proto_field::CONFIGSETTINGSPROTO_NAMESPACEPROTO_NAMESPACE,
                namespace,
            );
            for setting in settings {
                proto.message(
                    proto_field::CONFIGSETTINGSPROTO_NAMESPACEPROTO_SETTINGS,
                    |proto| dump_setting(proto, table, setting, &setting.name),
                )?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

fn dump_proto_table(
    proto: &mut ProtoWriter,
    table: &TableRef<'_>,
    history_field: u32,
    mappings: &[SettingFieldMapping],
) -> Result<(), SettingsReadError> {
    dump_history(proto, history_field, table.state)?;
    dump_mapping_level(proto, table, mappings, 0)
}

fn dump_mapping_level(
    proto: &mut ProtoWriter,
    table: &TableRef<'_>,
    mappings: &[SettingFieldMapping],
    depth: usize,
) -> Result<(), SettingsReadError> {
    let mut index = 0;
    while index < mappings.len() {
        if mappings[index].parents.len() == depth {
            dump_mapped_setting(proto, table, &mappings[index])?;
            index += 1;
            continue;
        }
        let parent = mappings[index].parents[depth];
        let start = index;
        while index < mappings.len()
            && mappings[index].parents.len() > depth
            && mappings[index].parents[depth] == parent
        {
            index += 1;
        }
        proto.message(parent, |proto| {
            dump_mapping_level(proto, table, &mappings[start..index], depth + 1)
        })?;
    }
    Ok(())
}

fn dump_mapped_setting(
    proto: &mut ProtoWriter,
    table: &TableRef<'_>,
    mapping: &SettingFieldMapping,
) -> Result<(), SettingsReadError> {
    if mapping.prefix {
        for setting in &table.state.document.settings {
            if setting.name.starts_with(mapping.name) {
                proto.message(mapping.field, |proto| {
                    dump_setting(proto, table, setting, &setting.name)
                })?;
            }
        }
    } else {
        proto.message(mapping.field, |proto| {
            if let Some(setting) = table.state.document.setting(mapping.name) {
                dump_setting(proto, table, setting, mapping.name)
            } else {
                proto.string(proto_field::SETTINGPROTO_NAME, mapping.name);
                Ok(())
            }
        })?;
    }
    Ok(())
}

fn dump_setting(
    proto: &mut ProtoWriter,
    table: &TableRef<'_>,
    setting: &SettingRecord,
    name: &str,
) -> Result<(), SettingsReadError> {
    proto.string(proto_field::SETTINGPROTO_ID, &setting.id);
    proto.string(proto_field::SETTINGPROTO_NAME, name);
    proto.string(proto_field::SETTINGPROTO_PKG, &setting.package_name);
    if let Some(value) = &setting.value {
        proto.string(
            proto_field::SETTINGPROTO_VALUE,
            &value.to_rust(table.path, &setting.name)?,
        );
    }
    if let Some(default) = &setting.default_value {
        proto.string(
            proto_field::SETTINGPROTO_DEFAULT_VALUE,
            &default.to_rust(table.path, &setting.name)?,
        );
        proto.boolean(
            proto_field::SETTINGPROTO_DEFAULT_FROM_SYSTEM,
            setting.default_from_system,
        );
    }
    Ok(())
}

fn dump_history(
    proto: &mut ProtoWriter,
    field: u32,
    state: &DocumentState,
) -> Result<(), SettingsReadError> {
    for operation in state.historical_operations_newest_first() {
        proto.message(field, |proto| {
            proto.int64(
                proto_field::SETTINGSOPERATIONPROTO_TIMESTAMP,
                operation.timestamp_millis,
            );
            proto.string(
                proto_field::SETTINGSOPERATIONPROTO_OPERATION,
                operation.operation,
            );
            if let Some(setting) = &operation.setting {
                proto.string(proto_field::SETTINGSOPERATIONPROTO_SETTING, setting);
            }
            Ok(())
        })?;
    }
    Ok(())
}

fn dump_proto_generations(
    proto: &mut ProtoWriter,
    authority: &AuthorityState,
    max_backing_stores: u32,
) -> Result<(), SettingsReadError> {
    let stores = generation_stores(authority);
    proto.int32(
        proto_field::GENERATIONREGISTRYPROTO_NUM_BACKING_STORES,
        stores.len() as i32,
    );
    proto.int32(
        proto_field::GENERATIONREGISTRYPROTO_NUM_MAX_BACKING_STORES,
        max_backing_stores as i32,
    );
    for (key, entries) in stores {
        proto.message(
            proto_field::GENERATIONREGISTRYPROTO_BACKING_STORES,
            |proto| {
                proto.int32(proto_field::BACKINGSTOREPROTO_KEY, key as i32);
                proto.int32(
                    proto_field::BACKINGSTOREPROTO_BACKING_STORE_SIZE,
                    entries.len().min(MEMORY_INT_ARRAY_MAX_SIZE as usize) as i32,
                );
                proto.int32(
                    proto_field::BACKINGSTOREPROTO_NUM_CACHED_ENTRIES,
                    entries.len() as i32,
                );
                for (name, generation) in entries {
                    proto.message(proto_field::BACKINGSTOREPROTO_CACHE_ENTRIES, |proto| {
                        proto.string(proto_field::CACHEENTRYPROTO_NAME, &name);
                        proto.int32(proto_field::CACHEENTRYPROTO_GENERATION, generation as i32);
                        Ok(())
                    })?;
                }
                Ok(())
            },
        )?;
    }
    Ok(())
}

fn generation_stores(authority: &AuthorityState) -> BTreeMap<u32, BTreeMap<String, u64>> {
    let mut stores = BTreeMap::new();
    for ((table, user_id), generation) in &authority.settings_generations {
        stores
            .entry(settings_key(*table, *user_id))
            .or_insert_with(BTreeMap::new)
            .insert("UNSET".to_owned(), *generation);
    }
    for ((table, user_id, name), generation) in &authority.settings_name_generations {
        stores
            .entry(settings_key(*table, *user_id))
            .or_insert_with(BTreeMap::new)
            .insert(name.clone(), *generation);
    }
    for (namespace, generation) in &authority.device_config_generations {
        stores
            .entry(4 << 28)
            .or_insert_with(BTreeMap::new)
            .insert(format!("{namespace}/"), *generation);
    }
    stores
}

fn settings_key(table: SettingsTable, user_id: u32) -> u32 {
    let kind = match table {
        SettingsTable::Global => 0,
        SettingsTable::System => 1,
        SettingsTable::Secure => 2,
        SettingsTable::Ssaid => 3,
    };
    (kind << 28) | user_id
}

fn dump_nullable(
    value: Option<&JavaString>,
    path: &Path,
    name: &str,
) -> Result<String, SettingsReadError> {
    value
        .map(|value| value.to_rust(path, name))
        .transpose()
        .map(|value| value.unwrap_or_else(|| "{null}".to_owned()))
}

fn java_hash(value: &str) -> i32 {
    value.encode_utf16().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(unit as i32)
    })
}

fn format_timestamp(timestamp_millis: i64) -> String {
    let mut buffer = [0_u8; 32];
    let length = unsafe {
        native_settings_provider_format_time(timestamp_millis, buffer.as_mut_ptr(), buffer.len())
    };
    if length == 0 {
        timestamp_millis.to_string()
    } else {
        String::from_utf8_lossy(&buffer[..length]).into_owned()
    }
}

fn borrowed_file(fd: i32) -> ManuallyDrop<File> {
    ManuallyDrop::new(unsafe { File::from_raw_fd(fd) })
}

fn dump_io(fd: i32, source: io::Error) -> SettingsReadError {
    SettingsReadError::Io {
        operation: "dump",
        path: PathBuf::from(format!("/proc/self/fd/{fd}")),
        source,
    }
}

#[derive(Default)]
struct ProtoWriter {
    bytes: Vec<u8>,
}

impl ProtoWriter {
    fn string(&mut self, field: u32, value: &str) {
        self.bytes(field, value.as_bytes());
    }

    fn boolean(&mut self, field: u32, value: bool) {
        self.varint(field, u64::from(value));
    }

    fn int32(&mut self, field: u32, value: i32) {
        self.varint(field, value as i64 as u64);
    }

    fn int64(&mut self, field: u32, value: i64) {
        self.varint(field, value as u64);
    }

    fn message(
        &mut self,
        field: u32,
        write: impl FnOnce(&mut ProtoWriter) -> Result<(), SettingsReadError>,
    ) -> Result<(), SettingsReadError> {
        let mut nested = ProtoWriter::default();
        write(&mut nested)?;
        self.bytes(field, &nested.bytes);
        Ok(())
    }

    fn bytes(&mut self, field: u32, bytes: &[u8]) {
        encode_varint(&mut self.bytes, u64::from(field << 3 | 2));
        encode_varint(&mut self.bytes, bytes.len() as u64);
        self.bytes.extend_from_slice(bytes);
    }

    fn varint(&mut self, field: u32, value: u64) {
        encode_varint(&mut self.bytes, u64::from(field << 3));
        encode_varint(&mut self.bytes, value);
    }
}

fn encode_varint(output: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        output.push(value as u8 | 0x80);
        value >>= 7;
    }
    output.push(value as u8);
}
