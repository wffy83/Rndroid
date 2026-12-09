// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Internal Lifecycle event/state values; not a frozen Android APP SDK.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Event { Create = 0, Start = 1, Resume = 2, Pause = 3, Stop = 4, Destroy = 5 }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum State { Destroyed = 0, Initialized = 1, Created = 2, Started = 3, Resumed = 4 }

impl Event {
    pub fn target_state(self) -> State {
        match self {
            Self::Create | Self::Stop => State::Created,
            Self::Start | Self::Pause => State::Started,
            Self::Resume => State::Resumed,
            Self::Destroy => State::Destroyed,
        }
    }
}
