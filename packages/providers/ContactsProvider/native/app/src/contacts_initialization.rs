// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Concrete locale-sensitive objects allocated by CP2's INITIALIZE task. SQL
//! statements belong to the shared SQLiteStatement owner, not APP sqlite peers.
use super::contacts_database::ContactsDatabaseHelper;
use super::contacts_provider::{lock, required, ContactsProvider2, GlobalSearchSupport};
use super::locale_set::LocaleSet;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use native_sqlite_runtime_client::{Database, DatabaseError, Statement};
use std::sync::{
    atomic::{AtomicBool, AtomicI32, Ordering},
    Arc, Mutex, Weak,
};

fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
fn hash(value: &[u16]) -> i32 {
    value.iter().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
    })
}
fn convert_set(input: Option<&[u16]>) -> Result<Vec<Vec<u16>>, CallbackFailure> {
    let mut set = Vec::<Vec<u16>>::new();
    if let Some(input) = input {
        let mut split: Vec<_> = input.split(|unit| *unit == u16::from(b',')).collect();
        // String.split(",") discards trailing empty strings, except that an
        // empty input produces the original single empty String.
        if !input.is_empty() {
            while split.last() == Some(&&[][..]) {
                split.pop();
            }
        }
        for value in split {
            let first = value
                .iter()
                .position(|unit| *unit > 0x20)
                .unwrap_or(value.len());
            let end = value
                .iter()
                .rposition(|unit| *unit > 0x20)
                .map_or(first, |index| index + 1);
            let trimmed = &value[first..end];
            let value = native_string_case_client::uppercase_default(trimmed)?
                .unwrap_or_else(|| trimmed.to_vec());
            if !set.contains(&value) {
                let index = set
                    .iter()
                    .position(|other| hash(other) > hash(&value))
                    .unwrap_or(set.len());
                set.insert(index, value);
            }
        }
    }
    Ok(set)
}
#[allow(dead_code)] // Preserve real constructor state; name CRUD is still outside this batch.
pub(crate) struct NameSplitter {
    pub(crate) prefixes: Vec<Vec<u16>>,
    pub(crate) last_name_prefixes: Vec<Vec<u16>>,
    pub(crate) suffixes: Vec<Vec<u16>>,
    pub(crate) conjunctions: Vec<Vec<u16>>,
    pub(crate) locale: LocaleValue,
    pub(crate) language: Vec<u16>,
    pub(crate) max_suffix_length: usize,
}
impl NameSplitter {
    pub(crate) fn new(
        prefixes: Option<&[u16]>,
        last_name_prefixes: Option<&[u16]>,
        suffixes: Option<&[u16]>,
        conjunctions: Option<&[u16]>,
        locale: Option<LocaleValue>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let prefixes = convert_set(prefixes)?;
        let last_name_prefixes = convert_set(last_name_prefixes)?;
        let suffixes = convert_set(suffixes)?;
        let conjunctions = convert_set(conjunctions)?;
        let locale = match locale {
            Some(locale) => locale,
            None => super::locale_values::default_value()?,
        };
        let language = locale
            .language()
            .map_err(super::locale_values::fields_failure)?;
        let language = native_string_case_client::lowercase_default(&language)?.unwrap_or(language);
        let max_suffix_length = suffixes.iter().map(Vec::len).max().unwrap_or(0);
        Ok(Arc::new(Self {
            prefixes,
            last_name_prefixes,
            suffixes,
            conjunctions,
            locale,
            language,
            max_suffix_length,
        }))
    }
}
#[allow(dead_code)] // Original constructed lookup state, not a claim that name CRUD is paired.
pub(crate) struct StructuredNameLookupBuilder {
    pub(crate) provider: Weak<ContactsProvider2>,
    pub(crate) splitter: Arc<NameSplitter>,
    pub(crate) nickname_clusters: [Option<Vec<Vec<u16>>>; 4],
    pub(crate) builder: Mutex<Vec<u16>>,
    pub(crate) names: Mutex<[Option<Vec<u16>>; 10]>,
}
impl StructuredNameLookupBuilder {
    fn new(provider: &Arc<ContactsProvider2>, splitter: Arc<NameSplitter>) -> Arc<Self> {
        Arc::new(Self {
            provider: Arc::downgrade(provider),
            splitter,
            nickname_clusters: [None, None, None, None],
            builder: Mutex::new(Vec::new()),
            names: Mutex::new(Default::default()),
        })
    }
}
#[allow(dead_code)] // Original locale capture for later postal parsing.
pub(crate) struct PostalSplitter {
    pub(crate) locale: LocaleValue,
}
#[allow(dead_code)] // Preserve same database and lazy Bloom state until their real consumers.
pub(crate) struct CommonNicknameCache {
    pub(crate) database: Database,
    // Original lazily allocated Bloom filter and empty per-instance lookup map.
    pub(crate) bloom: Mutex<Option<Vec<u64>>>,
}
#[allow(dead_code)] // Original statements/captures retain their initialization and drop effects.
pub(crate) struct LegacyApiSupport {
    pub(crate) context: Context,
    pub(crate) provider: Weak<ContactsProvider2>,
    pub(crate) helper: Arc<ContactsDatabaseHelper>,
    pub(crate) search: Arc<GlobalSearchSupport>,
    pub(crate) phonetic_splitter: Arc<NameSplitter>,
    pub(crate) data_mimetype: Statement,
    pub(crate) data_raw_contact_id: Statement,
    pub(crate) mimetype_email: i64,
    pub(crate) mimetype_im: i64,
    pub(crate) mimetype_postal: i64,
}
impl LegacyApiSupport {
    fn new(provider: &Arc<ContactsProvider2>) -> Result<Arc<Self>, CallbackFailure> {
        let context = provider.context()?;
        let helper = provider.helper()?;
        let search = required(lock(&provider.fields).global_search.clone())?;
        let resources =
            required(context.context_resources().map_err(
                native_system_resources_client::ResourceReadError::into_callback_failure,
            )?)?;
        let conjunctions = resources
            .string(super::resource_ids::framework::COMMON_NAME_CONJUNCTIONS)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .encode_utf16()
            .collect::<Vec<_>>();
        let locale = super::locale_values::default_value()?;
        let phonetic_splitter = NameSplitter::new(
            Some(&[]),
            Some(&[]),
            Some(&[]),
            Some(&conjunctions),
            Some(locale),
        )?;
        let database = helper
            .readable()
            .map_err(DatabaseError::into_callback_failure)?;
        let data_mimetype = database
            .compile_statement(&units("SELECT mimetype_id FROM data WHERE _id=?"))
            .map_err(DatabaseError::into_callback_failure)?;
        let data_raw_contact_id = database
            .compile_statement(&units("SELECT raw_contact_id FROM data WHERE _id=?"))
            .map_err(DatabaseError::into_callback_failure)?;
        let mimetype_email =
            helper.mime_type_id(Some(&units("vnd.android.cursor.item/email_v2")))?;
        let mimetype_im = helper.mime_type_id(Some(&units("vnd.android.cursor.item/im")))?;
        let mimetype_postal =
            helper.mime_type_id(Some(&units("vnd.android.cursor.item/postal-address_v2")))?;
        Ok(Arc::new(Self {
            context,
            provider: Arc::downgrade(provider),
            helper,
            search,
            phonetic_splitter,
            data_mimetype,
            data_raw_contact_id,
            mimetype_email,
            mimetype_im,
            mimetype_postal,
        }))
    }
}

pub(crate) struct ContactAggregator {
    #[allow(dead_code)] // Nonempty aggregation consumers remain explicitly unpaired.
    pub(crate) provider: Weak<ContactsProvider2>,
    #[allow(dead_code)]
    pub(crate) helper: Arc<ContactsDatabaseHelper>,
    #[allow(dead_code)]
    pub(crate) photo_priority_context: Context,
    #[allow(dead_code)]
    pub(crate) splitter: Arc<NameSplitter>,
    #[allow(dead_code)]
    pub(crate) nicknames: Arc<CommonNicknameCache>,
    pub(crate) enabled: AtomicBool,
    #[allow(dead_code)]
    pub(crate) version: i32,
    #[allow(dead_code)]
    pub(crate) profile: bool,
    #[allow(dead_code)]
    pub(crate) statements: Vec<Statement>,
    #[allow(dead_code)]
    pub(crate) mimetype_email: i64,
    #[allow(dead_code)]
    pub(crate) mimetype_identity: i64,
    #[allow(dead_code)]
    pub(crate) mimetype_photo: i64,
    #[allow(dead_code)]
    pub(crate) mimetype_phone: i64,
    #[allow(dead_code)]
    pub(crate) raw_contact_query: Vec<u16>,
    #[allow(dead_code)]
    pub(crate) contact_query: Vec<u16>,
}
impl ContactAggregator {
    fn new(
        provider: &Arc<ContactsProvider2>,
        helper: Arc<ContactsDatabaseHelper>,
        splitter: Arc<NameSplitter>,
        nicknames: Arc<CommonNicknameCache>,
        version: i32,
        profile: bool,
    ) -> Result<Arc<Self>, CallbackFailure> {
        // Original createPhotoPriorityResolver(context) only captures Context;
        // it does not scan packages or allocate another service/cache authority.
        let photo_priority_context = provider.context()?;
        let database = helper
            .readable()
            .map_err(DatabaseError::into_callback_failure)?;
        let mut statements = Vec::new();
        for sql in [
            concat!("INSERT OR REPLACE INTO agg_presence(presence_contact_id, mode, chat_capability)",
                " SELECT presence_contact_id,mode,chat_capability FROM presence WHERE (mode * 10 + chat_capability)",
                " = (SELECT MAX (mode * 10 + chat_capability) FROM presence WHERE presence_contact_id=?) AND presence_contact_id=?;"),
            "SELECT COUNT(_id) FROM raw_contacts WHERE contact_id=? AND _id<>?",
            "DELETE FROM agg_presence WHERE presence_contact_id=?",
            "UPDATE raw_contacts SET aggregation_needed=1 WHERE _id=? AND aggregation_needed=0",
            "UPDATE contacts SET photo_id=?,photo_file_id=?  WHERE _id=?",
            "UPDATE contacts SET name_raw_contact_id=?  WHERE _id=?",
            "UPDATE contacts SET lookup=?  WHERE _id=?",
            concat!("UPDATE contacts SET starred=(SELECT (CASE WHEN COUNT(starred)=0 THEN 0 ELSE 1 END)",
                " FROM raw_contacts WHERE contact_id=contacts._id AND starred=1) WHERE _id=?"),
            concat!("UPDATE contacts SET send_to_voicemail=(CASE WHEN (SELECT COUNT( send_to_voicemail) FROM raw_contacts",
                " WHERE contact_id=contacts._id AND send_to_voicemail=1) = (SELECT COUNT(send_to_voicemail)",
                " FROM raw_contacts WHERE contact_id=contacts._id) THEN 1 ELSE 0 END) WHERE _id=?"),
            concat!("UPDATE contacts SET pinned = IFNULL((SELECT MIN(pinned) FROM raw_contacts",
                " WHERE contact_id=contacts._id AND pinned>0),0) WHERE _id=?"),
            "UPDATE raw_contacts SET contact_id=?, aggregation_needed=0 WHERE _id=?",
            "UPDATE raw_contacts SET contact_id=? WHERE _id=?",
            "UPDATE presence SET presence_contact_id=? WHERE presence_raw_contact_id=?",
            concat!("UPDATE contacts SET name_raw_contact_id=?, photo_id=?, photo_file_id=?, send_to_voicemail=?, ",
                "custom_ringtone=?, x_last_time_contacted=?, x_times_contacted=?, starred=?, pinned=?, ",
                "has_phone_number=?, lookup=?, contact_last_updated_timestamp=?  WHERE _id=?"),
            concat!("INSERT INTO contacts (name_raw_contact_id, photo_id, photo_file_id, send_to_voicemail, ",
                "custom_ringtone, x_last_time_contacted, x_times_contacted, starred, pinned, has_phone_number, ",
                "lookup, contact_last_updated_timestamp)  VALUES (?,?,?,?,?,?,?,?,?,?,?,?)"),
            "UPDATE raw_contacts SET pinned=0 WHERE _id=?",
        ] {
            statements.push(database.compile_statement(&units(sql)).map_err(DatabaseError::into_callback_failure)?);
        }
        let mimetype_email =
            helper.mime_type_id(Some(&units("vnd.android.cursor.item/email_v2")))?;
        let mimetype_identity =
            helper.mime_type_id(Some(&units("vnd.android.cursor.item/identity")))?;
        let mimetype_photo = helper.mime_type_id(Some(&units("vnd.android.cursor.item/photo")))?;
        let mimetype_phone =
            helper.mime_type_id(Some(&units("vnd.android.cursor.item/phone_v2")))?;
        let name = helper.structured_name_mime_type_id()?;
        let base = format!(concat!("SELECT raw_contacts._id,raw_contacts.display_name,raw_contacts.display_name_source,",
            "accounts.account_type,accounts.account_name,accounts.data_set,sourceid,custom_ringtone,send_to_voicemail,",
            "x_last_time_contacted,x_times_contacted,starred,pinned,data._id,data.mimetype_id,is_super_primary,data14,",
            " EXISTS(SELECT 1  FROM data d  WHERE d.mimetype_id={}  AND d.raw_contact_id=raw_contacts._id AND d.is_super_primary=1)",
            " FROM raw_contacts JOIN accounts ON (accounts._id=raw_contacts.account_id)",
            " LEFT OUTER JOIN data ON (data.raw_contact_id=raw_contacts._id AND ((mimetype_id={} AND data15 NOT NULL)",
            " OR (mimetype_id={} AND data1 NOT NULL)))"), name, mimetype_photo, mimetype_phone);
        let raw_contact_query = units(&format!("{base} WHERE raw_contacts._id=?"));
        // The original calls getMimeTypeIdForStructuredName again for its second
        // formatted query; preserve the actual shared helper access point.
        helper.structured_name_mime_type_id()?;
        let contact_query = units(&format!("{base} WHERE contact_id=? AND deleted=0"));
        Ok(Arc::new(Self {
            provider: Arc::downgrade(provider),
            helper,
            photo_priority_context,
            splitter,
            nicknames,
            enabled: AtomicBool::new(true),
            version,
            profile,
            statements,
            mimetype_email,
            mimetype_identity,
            mimetype_photo,
            mimetype_phone,
            raw_contact_query,
            contact_query,
        }))
    }
}
pub(crate) static AGGREGATION_VERSION: AtomicI32 = AtomicI32::new(0);

pub(crate) fn initialize(provider: &Arc<ContactsProvider2>) -> Result<(), CallbackFailure> {
    let legacy = LegacyApiSupport::new(provider)?;
    lock(&provider.fields).legacy = Some(legacy);
    let locales = LocaleSet::new_default()?;
    lock(&provider.fields).locales = Some(locales.clone());
    let splitter = provider
        .helper()?
        .create_name_splitter(Some(locales.primary_locale()?))?;
    lock(&provider.fields).name_splitter = Some(splitter.clone());
    let lookup = StructuredNameLookupBuilder::new(provider, splitter.clone());
    lock(&provider.fields).name_lookup = Some(lookup);
    let postal = Arc::new(PostalSplitter {
        locale: locales.primary_locale()?,
    });
    lock(&provider.fields).postal_splitter = Some(postal);
    let database = provider
        .helper()?
        .readable()
        .map_err(DatabaseError::into_callback_failure)?;
    let nicknames = Arc::new(CommonNicknameCache {
        database,
        bloom: Mutex::new(None),
    });
    lock(&provider.fields).nicknames = Some(nicknames.clone());
    super::contact_locale_utils::set_locales(locales)?;
    let context = provider.context()?;
    let resolver = context
        .content_resolver()
        .map_err(native_context_sdk::Error::into_callback_failure)?;
    let value = native_settings_app_sdk::global_int(
        &resolver.resolver_client(),
        "new_contact_aggregator",
        1,
    )?;
    let version = if value == 0 { 4 } else { 5 };
    AGGREGATION_VERSION.store(version, Ordering::SeqCst);
    let aggregator = ContactAggregator::new(
        provider,
        provider.helper()?,
        splitter.clone(),
        nicknames.clone(),
        version,
        false,
    )?;
    lock(&provider.fields).contacts_aggregator = Some(aggregator.clone());
    aggregator.enabled.store(
        super::contacts_properties::aggregate_contacts()?.unwrap_or(true),
        Ordering::SeqCst,
    );
    let profile = ContactAggregator::new(
        provider,
        provider.profile_helper()?,
        splitter,
        nicknames,
        4,
        true,
    )?;
    lock(&provider.fields).profile_aggregator = Some(profile.clone());
    profile.enabled.store(
        super::contacts_properties::aggregate_contacts()?.unwrap_or(true),
        Ordering::SeqCst,
    );
    let search = super::contacts_search::SearchIndexManager::new(provider)?;
    lock(&provider.fields).search = Some(search);
    let root = context
        .files_directory_path()
        .map_err(native_context_sdk::Error::into_callback_failure)?;
    let root = native_file_path_client::FilePath::new(Some(&root))
        .map_err(super::photo_store::path_failure)?;
    let photos = super::photo_store::PhotoStore::new(&root, provider.helper()?)?;
    lock(&provider.fields).contacts_photo_store = Some(photos);
    // Original evaluates getFilesDir AGAIN before constructing its profile child.
    let root = context
        .files_directory_path()
        .map_err(native_context_sdk::Error::into_callback_failure)?;
    let root = native_file_path_client::FilePath::new(Some(&root))
        .map_err(super::photo_store::path_failure)?;
    let profile_root = root
        .child(Some(&units("profile")))
        .map_err(super::photo_store::path_failure)?;
    let photos = super::photo_store::PhotoStore::new(&profile_root, provider.profile_helper()?)?;
    lock(&provider.fields).profile_photo_store = Some(photos);
    super::data_row_handlers::initialize(provider, false)?;
    super::data_row_handlers::initialize(provider, true)?;
    provider.switch_to_contacts()
}
