// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PinnedSliceState and SliceManagerService's shared map lock.
use super::{callback, lock, Roles, SliceAddress, CONTENT};
use binder::{binder_impl::IBinderInternal, DeathRecipient, IBinder, SpIBinder};
use native_framework::{native_bundle_object_client::Parcelable,
    native_content_runtime::{ContentArguments, ContentCall, ContentError, ContentUri, ContentValue,
        NativeContentResolver, ProviderLease},
    native_slice_manager::{SpecArray, UriArray}, native_uri::{parcelable_reference, Uri}};
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, Handler, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use std::{collections::{BTreeMap, btree_map::{Entry, OccupiedEntry}}, sync::{Arc, Mutex, Weak}};

const PROVIDER_TIMEOUT_MS: u64 = 5000;

struct Listener {
    token: SpIBinder,
    death: Option<DeathRecipient>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        if let Some(death) = self.death.as_mut() {
            let _ = self.token.unlink_to_death(death);
        }
    }
}

struct Pin {
    id: u64,
    uri: Arc<Uri>,
    provider: Option<String>,
    user: i32,
    listeners: Vec<Listener>,
    supported: Option<SpecArray>,
    pinned: bool,
}

enum Work {
    Notify { uri: Arc<Uri>, pinned: bool },
    Usage { host: String, provider: String, user: i32 },
}

struct Dispatch(Weak<PinnedSlices>);

impl TypedEventDispatcher<Work> for Dispatch {
    fn dispatch(&self, event: Work) {
        self.try_dispatch(event).expect("SliceManagerService Handler callback failed");
    }

    fn try_dispatch(&self, event: Work) -> Result<(), CallbackFailure> {
        match self.0.upgrade() {
            Some(owner) => owner.dispatch(event),
            None => Ok(()),
        }
    }
}

#[derive(Default)]
struct State {
    pins: BTreeMap<Vec<u16>, Pin>,
    next_id: u64,
}

pub(crate) struct PinnedSlices {
    state: Mutex<State>,
    resolver: NativeContentResolver,
    work: TypedHandler<Work>,
    anr: TypedHandler<Arc<ProviderLease>>,
    roles: Arc<Roles>,
}

impl PinnedSlices {
    pub fn new(resolver: NativeContentResolver, handler: &Handler, main: &Handler,
        roles: Arc<Roles>) -> Arc<Self> {
        let anr = main.typed(Arc::new(|lease: Arc<ProviderLease>| {
            if let Err(error) = lease.app_not_responding_via_provider() {
                warn(&format!("Unable to report unresponsive slice Provider: {error}"));
            }
        }));
        Arc::new_cyclic(|owner: &Weak<Self>| {
            let work = handler.typed(Arc::new(Dispatch(owner.clone())));
            Self { state: Mutex::new(State::default()), resolver, work, anr, roles }
        })
    }

    pub fn pin(self: &Arc<Self>, uri: Arc<Uri>, provider: Option<String>, user: i32, host_user: i32, host: &str,
        specs: Option<SpecArray>, token: SpIBinder) -> Result<(), CallbackFailure> {
        let key = uri.spelling();
        {
            let mut state = lock(&self.state);
            let State { pins, next_id } = &mut *state;
            let entry = pins.entry(key.clone()).or_insert_with(|| {
                *next_id += 1;
                Pin { id: *next_id, uri: uri.clone(), provider: provider.clone(), user,
                    listeners: Vec::new(), supported: None, pinned: false }
            });
            if !entry.listeners.iter().any(|listener| listener.token == token) {
                let mut listener = Listener { token, death: None };
                if listener.token.is_remote() {
                    let weak = Arc::downgrade(self);
                    let id = entry.id;
                    let key = key.clone();
                    let mut death = DeathRecipient::new(move || {
                        if let Some(owner) = weak.upgrade() {
                            owner.recheck_listeners(&key, id);
                        }
                    });
                    // The original records the listener even if linkToDeath sees a dead Binder.
                    if listener.token.link_to_death(&mut death).is_ok() {
                        listener.death = Some(death);
                    }
                }
                entry.listeners.push(listener);
            }
            merge_specs(&mut entry.supported, specs)?;
            if !std::mem::replace(&mut entry.pinned, true) {
                self.post(Work::Notify { uri, pinned: true });
            }
        }
        if let Some(provider) = provider.filter(|provider| provider != host) {
            self.post(Work::Usage { host: host.to_owned(), provider, user: host_user });
        }
        Ok(())
    }

    pub fn unpin(&self, uri: &Uri, token: &SpIBinder) {
        let mut state = lock(&self.state);
        let key = uri.spelling();
        let Entry::Occupied(mut pin) = state.pins.entry(key) else {
            warn(&format!("Slice {} not pinned", String::from_utf16_lossy(&uri.spelling())));
            return;
        };
        if let Some(index) = pin.get().listeners.iter().position(|listener| listener.token == *token) {
            pin.get_mut().listeners.remove(index);
        }
        self.remove_if_unpinned(pin);
    }

    fn recheck_listeners(&self, key: &[u16], id: u64) {
        let mut state = lock(&self.state);
        let Entry::Occupied(mut pin) = state.pins.entry(key.to_vec()) else { return };
        if pin.get().id != id {
            return;
        }
        pin.get_mut().listeners.retain(|listener| listener.token.is_binder_alive());
        self.remove_if_unpinned(pin);
    }

    fn remove_if_unpinned(&self, pin: OccupiedEntry<'_, Vec<u16>, Pin>) {
        if pin.get().listeners.is_empty() {
            let pin = pin.remove();
            if pin.pinned {
                self.post(Work::Notify { uri: pin.uri, pinned: false });
            }
        }
    }

    pub fn specs(&self, uri: &Uri) -> Result<Option<SpecArray>, CallbackFailure> {
        lock(&self.state).pins.get(&uri.spelling()).map(|pin| pin.supported.clone())
            .ok_or_else(|| native_framework::native_throwable_sdk::illegal_state_message(Some(
                &format!("Slice {} not pinned", String::from_utf16_lossy(&uri.spelling()))
                    .encode_utf16().collect::<Vec<_>>())))
    }

    pub fn for_provider(&self, package: &str, user: i32) -> Result<UriArray, CallbackFailure> {
        let state = lock(&self.state);
        let mut uris = Vec::new();
        for pin in state.pins.values() {
            if pin.user == user && pin.provider.as_deref() == Some(package) {
                uris.push(Some(SliceAddress::read(&pin.uri, user)?.without_user(&pin.uri)));
            }
        }
        Ok(UriArray(uris))
    }

    pub fn user_stopping(&self, user: i32) {
        lock(&self.state).pins.retain(|_, pin| pin.user != user);
    }

    fn post(&self, event: Work) {
        if let Err(error) = self.work.send(event, MessageOptions::default()) {
            warn(&format!("Slice service Handler rejected message: {error:?}"));
        }
    }

    fn dispatch(&self, event: Work) -> Result<(), CallbackFailure> {
        match event {
            Work::Notify { uri, pinned } => self.notify_provider(uri, pinned),
            Work::Usage { host, provider, user } => self.roles.report_pin(&host, &provider, user),
        }
    }

    fn notify_provider(&self, uri: Arc<Uri>, pinned: bool) -> Result<(), CallbackFailure> {
        if uri.scheme() != Some(CONTENT) {
            return Ok(());
        }
        let Some(authority) = uri.authority()? else { return Ok(()) };
        let spelling = String::from_utf16(&uri.spelling()).map_err(callback)?;
        let address = ContentUri::parse(spelling.clone()).map_err(content_error)?;
        let Some(lease) = self.resolver.acquire_unstable_client(&address, self.resolver.context_user_id())
            .map_err(content_error)? else { return Ok(()) };
        let extras = ContentArguments(BTreeMap::from([("slice_uri".to_owned(),
            ContentValue::Parcelable(unsafe { Parcelable::from_owned(parcelable_reference(uri)) }))]));
        let lease = Arc::new(lease);
        let token = CallbackToken::new();
        self.anr.send_delayed(lease.clone(), PROVIDER_TIMEOUT_MS, MessageOptions {
            asynchronous: true, callback_token: Some(token), ..Default::default()
        }).map_err(callback)?;
        let result = lease.call(&ContentCall {
            authority: String::from_utf16_lossy(&authority),
            method: if pinned { "pin" } else { "unpin" }.to_owned(),
            argument: None,
            extras: Some(extras),
        });
        self.anr.handler().remove_callbacks(token, None);
        let result = match result {
            Ok(_) => Ok(()),
            Err(error) if is_provider_exception(&error) => {
                warn(&format!("Unable to contact {spelling}: {error}"));
                Ok(())
            }
            Err(error) => Err(content_error(error)),
        };
        let close = lease.release().map(|_| ()).map_err(content_error);
        result.and(close)
    }
}

fn merge_specs(current: &mut Option<SpecArray>, offered: Option<SpecArray>) -> Result<(), CallbackFailure> {
    let Some(existing) = current else {
        *current = offered;
        return Ok(());
    };
    let mut common = Vec::new();
    for previous in &existing.0 {
        let previous = previous.as_ref().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let offered = offered.as_ref().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        for candidate in &offered.0 {
            let candidate = candidate.as_ref().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            if previous.kind() == candidate.kind() {
                let supported = if previous.revision() <= candidate.revision() { previous } else { candidate };
                common.push(Some(supported.clone()));
                break;
            }
        }
    }
    *current = Some(SpecArray(common));
    Ok(())
}

fn content_error(error: ContentError) -> CallbackFailure {
    match error {
        ContentError::Original(failure) => failure,
        error => callback(error),
    }
}

fn is_provider_exception(error: &ContentError) -> bool {
    use native_framework::native_throwable_sdk::{has_catch_membership, CatchMembership};
    error.is_provider_remote_exception() || matches!(error, ContentError::Original(failure)
        if has_catch_membership(failure, CatchMembership::Exception))
}

fn warn(message: &str) {
    use native_framework::native_log_output as log;
    log::warning_record(log::SYSTEM, "PinnedSliceState", message);
}
