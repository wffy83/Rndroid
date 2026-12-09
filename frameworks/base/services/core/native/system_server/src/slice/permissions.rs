// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original per-package grants, reverse cleanup and delayed writeback on the service Looper.
use super::{lock, records::{Client, ClientAuthority, PackageUser, Provider, Record, RecordKey, SlicePath}};
use native_framework::native_handler_runtime::{Handler, MessageOptions, TypedHandler};
use std::{collections::{BTreeMap, BTreeSet}, path::PathBuf, sync::{Arc, Mutex}};

const WRITE_GRACE_MS: u64 = 500;
const CACHE_PERIOD_MS: u64 = 5 * 60 * 1000;
const PERSIST: i32 = 2;

enum Work {
    Persist,
    Remove(PackageUser),
    Expire(RecordKey),
}

#[derive(Default)]
struct State {
    cache: BTreeMap<RecordKey, Record>,
    dirty: BTreeSet<RecordKey>,
}

pub(crate) struct Permissions {
    directory: PathBuf,
    state: Mutex<State>,
    work: TypedHandler<Work>,
}

impl Permissions {
    pub fn new(handler: &Handler, directory: PathBuf) -> Arc<Self> {
        Arc::new_cyclic(|owner: &std::sync::Weak<Self>| {
            let weak = owner.clone();
            let work = handler.typed(Arc::new(move |event| {
                if let Some(permissions) = weak.upgrade() {
                    permissions.dispatch(event);
                }
            }));
            Self { directory, state: Mutex::new(State::default()), work }
        })
    }

    fn load<'a>(&self, state: &'a mut State, key: &RecordKey) -> &'a mut Record {
        state.cache.entry(key.clone()).or_insert_with(|| {
            match key.read(&self.directory) {
                Ok(Some(record)) => {
                    self.post(Work::Expire(key.clone()), CACHE_PERIOD_MS, MessageOptions::default());
                    return record;
                }
                Ok(None) => {}
                Err(error) => warn(&format!("Can't read {key:?}: {error}")),
            }
            match key {
                RecordKey::Client(_) => Record::Client(Client::default()),
                RecordKey::Provider(_) => Record::Provider(Provider::default()),
            }
        })
    }

    fn client<'a>(&self, state: &'a mut State, key: &RecordKey) -> &'a mut Client {
        let Record::Client(client) = self.load(state, key) else { unreachable!() };
        client
    }

    fn provider<'a>(&self, state: &'a mut State, key: &RecordKey) -> &'a mut Provider {
        let Record::Provider(provider) = self.load(state, key) else { unreachable!() };
        provider
    }

    pub fn full_access(&self, package: &PackageUser) -> bool {
        let mut state = lock(&self.state);
        self.client(&mut state, &RecordKey::Client(package.clone())).full_access
    }

    pub fn allows(&self, package: &PackageUser, authority: &str, user: i32, path: &[Vec<u16>])
        -> bool {
        let mut state = lock(&self.state);
        let client = self.client(&mut state, &RecordKey::Client(package.clone()));
        client.full_access || client.authorities.get(&(authority.to_owned(), user))
            .is_some_and(|record| record.allows(path))
    }

    pub fn grant_full_access(&self, package: PackageUser) {
        let mut state = lock(&self.state);
        let key = RecordKey::Client(package);
        let client = self.client(&mut state, &key);
        if !std::mem::replace(&mut client.full_access, true) {
            self.mark_dirty(&mut state, key);
        }
    }

    pub fn grant(&self, package: PackageUser, provider: PackageUser, authority: String, path: SlicePath) {
        let mut state = lock(&self.state);
        let client_key = RecordKey::Client(package.clone());
        let client = self.client(&mut state, &client_key);
        let record = client.authorities.entry((authority.clone(), provider.user))
            .or_insert_with(|| ClientAuthority { provider: provider.clone(), paths: Vec::new() });
        if record.grant(path) {
            self.mark_dirty(&mut state, client_key);
        }
        let provider_key = RecordKey::Provider(provider);
        if self.provider(&mut state, &provider_key).entry(authority).or_default().insert(package) {
            self.mark_dirty(&mut state, provider_key);
        }
    }

    pub fn revoke(&self, package: PackageUser, provider_user: i32, authority: String, path: &[Vec<u16>]) {
        let mut state = lock(&self.state);
        let key = RecordKey::Client(package);
        let client = self.client(&mut state, &key);
        if client.authorities.get_mut(&(authority, provider_user)).is_some_and(|entry| entry.revoke(path)) {
            self.mark_dirty(&mut state, key);
        }
    }

    pub fn remove_package(&self, package: PackageUser) {
        let mut state = lock(&self.state);
        let provider = self.provider(&mut state, &RecordKey::Provider(package.clone())).clone();
        for (authority, clients) in provider {
            for client in clients {
                let key = RecordKey::Client(client);
                if self.client(&mut state, &key).authorities
                    .remove(&(authority.clone(), package.user)).is_some() {
                    self.mark_dirty(&mut state, key);
                }
            }
        }
        let key = RecordKey::Client(package.clone());
        *self.client(&mut state, &key) = Client::default();
        self.post(Work::Remove(package), 0, MessageOptions::default());
    }

    fn post(&self, work: Work, delay: u64, options: MessageOptions) {
        let result = if delay == 0 { self.work.send(work, options) }
            else { self.work.send_delayed(work, delay, options) };
        if let Err(error) = result {
            warn(&format!("Slice permission Handler rejected message: {error:?}"));
        }
    }

    fn mark_dirty(&self, state: &mut State, key: RecordKey) {
        state.dirty.insert(key);
        self.work.handler().remove_messages(PERSIST);
        self.post(Work::Persist, WRITE_GRACE_MS, MessageOptions { what: PERSIST, ..Default::default() });
    }

    fn dispatch(&self, work: Work) {
        let mut state = lock(&self.state);
        match work {
            Work::Persist => {
                let state = &mut *state;
                state.dirty.retain(|key| {
                    match key.write(&self.directory, &state.cache[key]) {
                        Ok(()) => false,
                        Err(error) => {
                            warn(&format!("Failed to save slice access file {key:?}: {error}"));
                            true
                        }
                    }
                });
            }
            Work::Remove(package) => {
                for key in [RecordKey::Client(package.clone()), RecordKey::Provider(package)] {
                    if let Err(error) = key.delete(&self.directory) {
                        warn(&format!("Failed to delete slice access file {key:?}: {error}"));
                    }
                    state.dirty.remove(&key);
                    state.cache.remove(&key);
                }
            }
            Work::Expire(key) => {
                if !state.dirty.contains(&key) {
                    state.cache.remove(&key);
                }
            }
        }
    }
}

fn warn(message: &str) {
    use native_framework::native_log_output as log;
    log::warning_record(log::SYSTEM, "SlicePermissionManager", message);
}
