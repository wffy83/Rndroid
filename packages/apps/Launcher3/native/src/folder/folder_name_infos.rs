// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FolderNameInfos construction; positive suggestion generation is
//! selected only by an actual folder, not by the provider's unconditional ctor.
pub struct FolderNameInfos{
    pub status:i32,
    pub labels:[Option<Vec<u16>>;4],
    pub scores:[Option<f32>;4],
}
impl Default for FolderNameInfos{
    fn default()->Self{Self::new()}
}
impl FolderNameInfos{
    pub fn new()->Self{Self{status:0,labels:[None,None,None,None],scores:[None,None,None,None]}}
}
