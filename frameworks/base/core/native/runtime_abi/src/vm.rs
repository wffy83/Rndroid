// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless original VMRuntime ABI mapping; no Build cache lives in this client code.

use super::RuntimeAbiFactsError;

pub(super) fn instruction_set_for_abi(abi: &str) -> Result<&'static str, RuntimeAbiFactsError> {
    match abi {
        "armeabi" | "armeabi-v7a" => Ok("arm"),
        "x86" => Ok("x86"),
        "x86_64" => Ok("x86_64"),
        "arm64-v8a" | "arm64-v8a-hwasan" => Ok("arm64"),
        "riscv64" => Ok("riscv64"),
        _ => Err(RuntimeAbiFactsError(format!("Unsupported ABI: {abi}"))),
    }
}

/// Implements API-34 VMRuntime.is64BitInstructionSet.
pub fn is_64_bit_instruction_set(instruction_set: &str) -> bool {
    instruction_set.contains("64")
}
