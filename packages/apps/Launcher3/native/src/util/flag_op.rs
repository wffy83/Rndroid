// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FlagOp composition. NO_OP is distinguished from every composed op.
use std::sync::Arc;

#[derive(Clone)]
pub struct FlagOp(Arc<Operation>);
enum Operation { Identity, Add(FlagOp, i32), Remove(FlagOp, i32) }
impl FlagOp {
    pub fn no_op() -> Self { Self(Arc::new(Operation::Identity)) }
    pub fn is_no_op(&self) -> bool { matches!(&*self.0, Operation::Identity) }
    pub fn apply(&self, flags: i32) -> i32 {
        match &*self.0 {
            Operation::Identity => flags,
            Operation::Add(previous, flag) => previous.apply(flags) | flag,
            Operation::Remove(previous, flag) => previous.apply(flags) & !flag,
        }
    }
    pub fn add_flag(&self, flag: i32) -> Self {
        Self(Arc::new(Operation::Add(self.clone(), flag)))
    }
    pub fn remove_flag(&self, flag: i32) -> Self {
        Self(Arc::new(Operation::Remove(self.clone(), flag)))
    }
    pub fn set_flag(&self, flag: i32, enable: bool) -> Self {
        if enable { self.add_flag(flag) } else { self.remove_flag(flag) }
    }
}
