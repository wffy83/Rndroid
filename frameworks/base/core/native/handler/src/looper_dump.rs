// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/Looper.java
//   Copyright (C) 2006 The Android Open Source Project

//! Original Looper.dump -> MessageQueue.dump -> same Message.toString/Printer.
//! The recursive queue monitor spans output; short Rust state borrows never do.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use super::message_dispatch::{RustMessageLifecycle, RustMessageDump};
use native_application_abi::SourceLease;

// A read-only active reference, never a cloned MessageRecord (whose Drop discards payload).
// Its enclosing source retires after the actual Message/target release has returned.
#[derive(Clone)]
struct DumpLoan {
    message: Option<Arc<dyn RustMessageDump>>,
    _target: Option<Arc<dyn ErasedMessageTarget>>,
    _source: Option<Arc<SourceLease>>,
}
impl fmt::Display for DumpLoan {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("active original MessageQueue dump reference")
    }
}
impl fmt::Debug for DumpLoan {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, out) }
}
impl std::error::Error for DumpLoan {}

fn unavailable(detail: &'static str) -> CallbackFailure {
    CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported, detail))
}
fn append(out: &mut Vec<u16>, value: &[u16]) -> Result<(), CallbackFailure> {
    out.try_reserve(value.len()).map_err(|_| shared_abi::text_allocation_failure())?;
    out.extend_from_slice(value);
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cursor {
    Message(usize),
    Barrier(SyncBarrierToken),
}
enum Entry {
    Message { message: Option<Arc<dyn RustMessageLifecycle>>,
        target: Arc<dyn ErasedMessageTarget>, source: Option<Arc<SourceLease>> },
    Barrier { token: SyncBarrierToken },
}
impl Entry {
    fn from_queue(entry: &QueueEntry) -> Self {
        match &entry.kind {
            EntryKind::Message(message) => Self::Message {
                message: message.target.dump_message(),
                target: message.target.clone(), source: message.handler_source.clone(),
            },
            EntryKind::Barrier(token) => Self::Barrier { token: *token },
        }
    }
    fn prepare(self) -> Prepared {
        match self {
            Self::Barrier { token } => Prepared::Barrier { token },
            Self::Message { message, target, source } => {
                // No queue state borrow here; the previous cursor loan remains alive
                // until this same-next Message has acquired its own outward field roots.
                let message = message.map(|message| message.dump_reference());
                Prepared::Message(Arc::new(DumpLoan { message,
                    _target: Some(target), _source: source }))
            },
        }
    }
}
enum Prepared {
    Message(Arc<DumpLoan>),
    Barrier { token: SyncBarrierToken },
}

enum Next { Entry(Entry), End, MissingIdentity, RetiredNextUnavailable }
fn next_after(state: &QueueState, current: Cursor) -> Next {
    let mut unknown = false;
    for (index, entry) in state.entries.iter().enumerate() {
        let key = match &entry.kind {
            EntryKind::Barrier(token) => Some(Cursor::Barrier(*token)),
            EntryKind::Message(message) => match message.target.dump_message() {
                Some(message) => Some(Cursor::Message(message.queue_message_identity())),
                None => { unknown = true; None },
            },
        };
        if key == Some(current) {
            return state.entries.get(index + 1).map_or(Next::End,
                |entry| Next::Entry(Entry::from_queue(entry)));
        }
    }
    // Queue membership describes next only while the same allocation is still here.
    // Message.recycleUnchecked may link next to sPool, or keep the prior next when full;
    // it does NOT clear next. The current Native pool/fields do not expose that link.
    // A re-enqueued same allocation above is known; an absent allocation is never proof
    // that its actual msg.next is null (it may also have moved to another queue).
    if unknown { Next::MissingIdentity } else { Next::RetiredNextUnavailable }
}

/// Original Looper.dump(Printer,prefix), with the actual unfiltered queue.
/// Consumes exactly one owned queue handle on every normal/error return; it retains the
/// queue through the final Printer call, without creating another Looper/Thread identity.
/// # Safety
/// owned_queue transfers a non-null SDK-compatible Arc<MessageQueue> from this same owner.
/// Printer/prefix remain live through RETURN. Printer may reenter this SAME queue and returns
/// its canonical owner CF; it must not unwind or retain borrowed line buffers.
pub unsafe fn dump_looper_on_owned_queue(owned_queue: *const c_void, prefix: &[u16],
    println: &mut dyn FnMut(&[u16]) -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
    let queue = Arc::from_raw(owned_queue.cast::<MessageQueue>());
    // Original header/Printer precede queue monitor acquisition and the single now read.
    let mut line = Vec::new();
    append(&mut line, prefix)?;
    append(&mut line, &shared_abi::original_looper_text(&queue)?)?;
    println(&line)?;
    let mut queue_prefix = Vec::new();
    append(&mut queue_prefix, prefix)?;
    append(&mut queue_prefix, &[b' ' as u16, b' ' as u16])?;
    let prefix = queue_prefix;
    let _monitor = queue.inner.monitor.enter();
    let now = queue.inner.clock.uptime_millis() as i64;
    let mut current = {
        let state = queue.inner.lock_state();
        state.entries.first().map(Entry::from_queue)
    }.map(Entry::prepare);
    let mut n: i32 = 0;
    while let Some(entry) = current {
        let (key, text, loan) = match entry {
            Prepared::Barrier { token } => {
                // The lowered barrier has real token/when fields, but no exported Message
                // allocation. Never replay old scalar fields after reentrant retirement.
                let when = {
                    let state = queue.inner.lock_state();
                    state.entries.iter().find_map(|entry| match &entry.kind {
                        EntryKind::Barrier(current) if *current == token => Some(entry.when_millis),
                        _ => None,
                    })
                }.ok_or_else(|| unavailable(
                    "NativeBoundary: retired synchronization barrier has no retained original Message fields"))?;
                let mut text = "{ when=".to_utf16_vec();
                append(&mut text, &crate::native_time_utils::format_duration(when.wrapping_sub(now)).map_err(|failure| {
                    #[cfg(target_os="android")]
                    { unsafe { CallbackFailure::from_owned_runtime_handle(failure.into_owned_handle()) } }
                    #[cfg(not(target_os="android"))]
                    { CallbackFailure::new(failure) }
                })?)?;
                append(&mut text, &format!(" barrier={} }}", token.0).to_utf16_vec())?;
                (Cursor::Barrier(token), text, None)
            },
            Prepared::Message(loan) => {
                let Some(message) = &loan.message else {
                    return Err(unavailable(
                        "NativeBoundary: queued typed/legacy Message has no original diagnostic fields/class projection"));
                };
                let key = Cursor::Message(message.queue_message_identity());
                let text = message.dump_message_text(now)?;
                (key, text, Some(loan))
            },
        };
        {
            let mut line = Vec::new();
            append(&mut line, &prefix)?;
            append(&mut line, &format!("Message {n}: ").to_utf16_vec())?;
            append(&mut line, &text)?;
            println(&line)?;
        }
        n = n.wrapping_add(1);
        // Read original msg.next AFTER formatting and Printer reentry, not a saved index.
        let next = {
            let state = queue.inner.lock_state();
            next_after(&state, key)
        };
        current = match next {
            Next::Entry(entry) => Some(entry.prepare()),
            Next::End => None,
            Next::RetiredNextUnavailable => return Err(match &loan {
                Some(_) => unavailable(
                    "NativeBoundary: same Message.next after retirement/pool or other-queue reentry is not represented"),
                None => unavailable("NativeBoundary: retired barrier's original Message.next is not represented"),
            }),
            Next::MissingIdentity => return Err(match &loan {
                Some(_) => unavailable(
                    "NativeBoundary: Message.next after reentry requires legacy/typed original identity"),
                None => unavailable("NativeBoundary: barrier next after reentry requires original Message identity"),
            }),
        };
    }
    // Original isPollingLocked reads !quitting before native polling; mQuitting is
    // read again after that call. Native polling is not inferred from mBlocked.
    let polling = queue.is_polling();
    let quitting = queue.inner.lock_state().quitting;
    let mut line = Vec::new();
    append(&mut line, &prefix)?;
    append(&mut line, &format!("(Total messages: {n}, polling={polling}, quitting={quitting})")
        .to_utf16_vec())?;
    println(&line)
}
