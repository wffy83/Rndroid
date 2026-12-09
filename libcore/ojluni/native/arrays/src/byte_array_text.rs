// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Arrays.toString(byte[]) value formatter, including signed byte values.

/// Formats the original nullable primitive array without interpreting it as text.
pub fn to_string(value:Option<&[u8]>)->Vec<u16>{
    let mut output=Vec::new();
    let result=super::array_format::write_bytes(value,&mut |text|{
        output.extend_from_slice(text);Ok::<(),std::convert::Infallible>(())
    });
    match result{Ok(())=>output,Err(never)=>match never{}}
}
