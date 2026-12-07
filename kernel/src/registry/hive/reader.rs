// SPDX-License-Identifier: GPL-3.0-or-later
// Read-only Rust adaptation of the registry access model in ReactOS FreeLoader
// boot/freeldr/freeldr/ntldr/registry.c, commit
// 9425bc517909906e8299c99653e2558c618a48bd (GPL-2.0-or-later).
// Copyright (C) 2014 Timo Kreuzer; Copyright (C) 2022 George Bisoc.
// Rust adaptation Copyright (c) 2026 Patrik Nilsson.
// Binary fields follow msuhanov/regf 88e878de51bae393143b0ac8daae6c2dfc256bf7.
// See licenses/reactos/NOTICE.md. This adapter does not import CMLIB internals.

use core::{fmt, iter::FusedIterator};
use super::data::{FileValues, FileValue};
pub const MAX_HIVE_BYTES: usize = 128 * 1024 * 1024;
pub const MAX_CELLS: u32 = 1 << 22;
pub const MAX_VISITS: u32 = 2 * MAX_CELLS;
pub const MAX_INDEX_DEPTH: usize = 8;
const BASE: usize = 4096;
pub(super) const NIL: u32 = u32::MAX;
pub(super) const SEGMENT_BYTES: usize = 16344;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Truncated, Signature, Version, Dirty, Checksum, Geometry, Cell, FreeCell,
    Kind, Name, Count, Cycle, Capacity, Unsupported(&'static str),
}
impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { write!(out,"{self:?}") }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Header {
    pub signature: [u8;4], pub sequence:u32, pub timestamp:u64,
    pub major:u32, pub minor:u32, pub kind:u32, pub format:u32,
    pub root_cell:u32, pub bins_length:u32, pub cluster:u32, pub checksum:u32,
}
pub(super) fn view(data:&[u8], at:usize, count:usize)->Result<&[u8],Error> {
    data.get(at..at.checked_add(count).ok_or(Error::Truncated)?).ok_or(Error::Truncated)
}
pub(super) fn word(data:&[u8],at:usize)->Result<u16,Error> {
    Ok(u16::from_le_bytes(view(data,at,2)?.try_into().unwrap()))
}
pub(super) fn dword(data:&[u8],at:usize)->Result<u32,Error> {
    Ok(u32::from_le_bytes(view(data,at,4)?.try_into().unwrap()))
}
fn quad(data:&[u8],at:usize)->Result<u64,Error> {
    Ok(u64::from_le_bytes(view(data,at,8)?.try_into().unwrap()))
}
pub fn header_checksum(data:&[u8])->Result<u32,Error> {
    let value=view(data,0,508)?.chunks_exact(4).fold(0,|sum,b|sum^u32::from_le_bytes(b.try_into().unwrap()));
    Ok(match value { 0=>1, u32::MAX=>u32::MAX-1, other=>other })
}
#[derive(Clone, Copy, Debug)]
pub(super) struct Budget(u32);
impl Budget {
    pub(super) fn new()->Self { Self(MAX_VISITS) }
    pub(super) fn spend(&mut self)->Result<(),Error> {
        self.0=self.0.checked_sub(1).ok_or(Error::Capacity)?; Ok(())
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Hive<'a> { pub(super) bytes:&'a [u8], header:Header, bins:u32, cells:u32 }
impl<'a> Hive<'a> {
    pub fn parse(bytes:&'a [u8])->Result<Self,Error> { Self::open(bytes,false) }
    pub fn inspect_mapped(bytes:&'a [u8])->Result<Self,Error> { Self::open(bytes,true) }
    fn open(bytes:&'a [u8],working:bool)->Result<Self,Error> {
        view(bytes,0,BASE)?;
        if view(bytes,0,4)?!=b"regf" {return Err(Error::Signature);}
        let header=Header { signature:*b"regf", sequence:dword(bytes,4)?, timestamp:quad(bytes,12)?,
            major:dword(bytes,20)?,minor:dword(bytes,24)?,kind:dword(bytes,28)?,format:dword(bytes,32)?,
            root_cell:dword(bytes,36)?,bins_length:dword(bytes,40)?,cluster:dword(bytes,44)?,checksum:dword(bytes,508)? };
        if header.major!=1 || !(3..=6).contains(&header.minor) || header.kind!=0 || header.format!=1 {
            return Err(Error::Version);
        }
        if !working && header.sequence!=dword(bytes,8)? {return Err(Error::Dirty);}
        if header_checksum(bytes)?!=header.checksum {return Err(Error::Checksum);}
        let end=BASE.checked_add(header.bins_length as usize).ok_or(Error::Geometry)?;
        if end>MAX_HIVE_BYTES {return Err(Error::Capacity);}
        if header.bins_length==0 || header.bins_length%4096!=0 {return Err(Error::Geometry);}
        view(bytes,0,end)?;
        let (mut offset,mut bins,mut cells)=(BASE,0u32,0u32);
        // Validate the physical container once. References are subsequently
        // resolved only to exact allocated-cell starts inside this inventory.
        while offset<end {
            if view(bytes,offset,4)?!=b"hbin" {return Err(Error::Signature);}
            let size=dword(bytes,offset+8)? as usize;
            if dword(bytes,offset+4)? as usize!=offset-BASE || size<4096 || size%4096!=0
                || size>end-offset {return Err(Error::Geometry);}
            let bin_end=offset+size;let mut cell=offset+32;
            while cell<bin_end {
                let raw=dword(bytes,cell)? as i32;
                let length=raw.checked_abs().ok_or(Error::Geometry)? as usize;
                if length<8 || length%8!=0 || length>bin_end-cell {return Err(Error::Geometry);}
                cell+=length;cells=cells.checked_add(1).ok_or(Error::Capacity)?;
                if cells>MAX_CELLS {return Err(Error::Capacity);}
            }
            offset=bin_end;bins+=1;
        }
        let hive=Self {bytes,header,bins,cells};hive.root()?;Ok(hive)
    }
    pub fn header(self)->Header {self.header}
    pub fn bytes(self)->&'a [u8] {self.bytes}
    pub fn bin_count(self)->u32 {self.bins}
    pub fn cell_count(self)->u32 {self.cells}
    pub fn root(self)->Result<Key<'a>,Error> {self.key(self.header.root_cell)}
    pub fn key(self,index:u32)->Result<Key<'a>,Error> {Key::open(self,index,&mut Budget::new())}
    pub fn allocated_cell(self,index:u32)->Result<&'a [u8],Error> {self.cell(index,&mut Budget::new())}
    pub(super) fn cell(self,index:u32,budget:&mut Budget)->Result<&'a [u8],Error> {
        if index==NIL || index&0x80000007!=0 {return Err(Error::Cell);}
        let wanted=BASE+index as usize;let end=BASE+self.header.bins_length as usize;
        let mut bin=BASE;
        while bin<end {
            budget.spend()?;let bin_end=bin+dword(self.bytes,bin+8)? as usize;
            if wanted>=bin+32 && wanted<bin_end {
                let mut at=bin+32;
                while at<bin_end {
                    budget.spend()?;let raw=dword(self.bytes,at)? as i32;
                    let length=raw.checked_abs().ok_or(Error::Geometry)? as usize;
                    if at==wanted {
                        if raw>=0 {return Err(Error::FreeCell);}
                        return view(self.bytes,at+4,length-4);
                    }
                    if at>wanted {break;}at+=length;
                }
                break;
            }
            bin=bin_end;
        }
        Err(Error::Cell)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Name<'a> { raw:&'a [u8], compressed:bool }
impl<'a> Name<'a> {
    pub(super) fn open(raw:&'a [u8],compressed:bool)->Result<Self,Error> {
        if !compressed && raw.len()%2!=0 {return Err(Error::Name);}
        Ok(Self{raw,compressed})
    }
    pub fn raw(self)->&'a [u8] {self.raw}
    pub fn compressed(self)->bool {self.compressed}
    pub fn len(self)->usize {self.raw.len()/if self.compressed {1}else{2}}
    pub fn is_empty(self)->bool {self.raw.is_empty()}
    pub fn units(self)->Units<'a> {Units{name:self,at:0}}
    pub fn eq_utf16(self,text:&[u16])->bool {self.len()==text.len() && self.units().eq(text.iter().copied())}
    pub fn copy_to(self,out:&mut [u16])->Result<usize,Error> {
        if out.len()<self.len() {return Err(Error::Capacity);}
        for (dst,unit) in out.iter_mut().zip(self.units()) {*dst=unit;}Ok(self.len())
    }
}
#[derive(Clone, Debug)]
pub struct Units<'a> {name:Name<'a>,at:usize}
impl Iterator for Units<'_> {
    type Item=u16;
    fn next(&mut self)->Option<u16> {
        if self.at==self.name.len() {return None;}
        let at=self.at;self.at+=1;
        Some(if self.name.compressed {u16::from(self.name.raw[at])}
             else {u16::from_le_bytes([self.name.raw[at*2],self.name.raw[at*2+1]])})
    }
    fn size_hint(&self)->(usize,Option<usize>) {let n=self.name.len()-self.at;(n,Some(n))}
}
impl ExactSizeIterator for Units<'_> {}
impl FusedIterator for Units<'_> {}

#[derive(Clone, Copy, Debug)]
pub struct Key<'a> {pub(super) hive:Hive<'a>,pub(super) index:u32,pub(super) record:&'a [u8]}
impl<'a> Key<'a> {
    fn open(hive:Hive<'a>,index:u32,budget:&mut Budget)->Result<Self,Error> {
        let record=hive.cell(index,budget)?;view(record,0,76)?;
        if &record[..2]!=b"nk" {return Err(Error::Kind);}
        if word(record,2)?&2!=0 {return Err(Error::Unsupported("cross-hive key"));}
        if record[13]&3!=0 {return Err(Error::Unsupported("layered key"));}
        Name::open(view(record,76,usize::from(word(record,72)?))?,word(record,2)?&0x20!=0)?;
        Ok(Self{hive,index,record})
    }
    pub(in crate::registry) fn hive_bytes(self)->&'a [u8] {self.hive.bytes}
    pub fn cell(self)->u32 {self.index}
    pub fn name(self)->Name<'a> {
        Name::open(&self.record[76..76+usize::from(word(self.record,72).unwrap())],self.flags()&0x20!=0).unwrap()
    }
    pub fn flags(self)->u16 {word(self.record,2).unwrap()}
    pub fn last_write_time(self)->u64 {quad(self.record,4).unwrap()}
    pub fn parent_cell(self)->Option<u32> {optional(dword(self.record,16).unwrap())}
    pub fn security_cell(self)->Option<u32> {optional(dword(self.record,44).unwrap())}
    pub fn volatile_subkey_count(self)->u32 {dword(self.record,24).unwrap()}
    pub fn class(self)->Result<&'a [u8],Error> {
        let length=usize::from(word(self.record,74)?);if length==0 {return Ok(&[]);}
        if length%2!=0 {return Err(Error::Name);}
        view(self.hive.allocated_cell(dword(self.record,48)?)?,0,length)
    }
    pub fn file_values(self)->Result<FileValues<'a>,Error> {FileValues::open(self)}
    pub fn values(self)->Result<Values<'a>,Error> {Ok(Values{values:self.file_values()?.contiguous_only(),failed:false})}
    pub fn subkeys(self)->Result<Subkeys<'a>,Error> {Subkeys::open(self)}
    pub fn find(self,name:&[u16])->Result<Option<Self>,Error> {
        for key in self.subkeys()? {let key=key?;if key.name().eq_utf16(name) {return Ok(Some(key));}}
        Ok(None)
    }
    pub fn find_value(self,name:&[u16])->Result<Option<Value<'a>>,Error> {
        for value in self.values()? {let value=value?;if value.name().eq_utf16(name) {return Ok(Some(value));}}
        Ok(None)
    }
}
fn optional(index:u32)->Option<u32> {(index!=NIL).then_some(index)}

#[derive(Clone, Copy, Debug)]
pub struct Value<'a> {inner:FileValue<'a>,bytes:&'a [u8]}
impl<'a> Value<'a> {
    pub fn cell(self)->u32 {self.inner.cell()}
    pub fn name(self)->Name<'a> {self.inner.name()}
    pub fn kind(self)->u32 {self.inner.kind()}
    pub fn flags(self)->u16 {self.inner.flags()}
    pub fn data(self)->&'a [u8] {self.bytes}
}
#[derive(Clone, Debug)]
pub struct Values<'a> {values:FileValues<'a>,failed:bool}
impl<'a> Iterator for Values<'a> {
    type Item=Result<Value<'a>,Error>;
    fn next(&mut self)->Option<Self::Item> {
        if self.failed {return None;}
        let value=self.values.next()?.and_then(|inner|
            inner.data().as_slice().map(|bytes|Value{inner,bytes}).ok_or(Error::Unsupported("segmented value data")));
        self.failed=value.is_err();Some(value)
    }
}
impl FusedIterator for Values<'_> {}

#[derive(Clone, Copy, Debug)]
struct Frame<'a> {index:u32,items:&'a [u8],stride:usize,position:usize,branch:bool}
#[derive(Clone, Debug)]
pub struct Subkeys<'a> {
    owner:Key<'a>,frames:[Option<Frame<'a>>;MAX_INDEX_DEPTH],depth:usize,
    remaining:u32,budget:Budget,done:bool,
}
impl<'a> Subkeys<'a> {
    fn open(owner:Key<'a>)->Result<Self,Error> {
        let remaining=dword(owner.record,20)?;if remaining>MAX_CELLS {return Err(Error::Capacity);}
        let mut iter=Self{owner,frames:[None;MAX_INDEX_DEPTH],depth:0,remaining,budget:Budget::new(),done:false};
        if remaining!=0 {iter.push(dword(owner.record,28)?)?;}Ok(iter)
    }
    fn push(&mut self,index:u32)->Result<(),Error> {
        if index==self.owner.index || self.frames[..self.depth].iter().flatten().any(|f|f.index==index) {return Err(Error::Cycle);}
        if self.depth==MAX_INDEX_DEPTH {return Err(Error::Capacity);}
        let data=self.owner.hive.cell(index,&mut self.budget)?;
        let signature=view(data,0,2)?;
        let (stride,branch)=match signature {b"ri"=>(4,true),b"li"=>(4,false),b"lf"|b"lh"=>(8,false),_=>return Err(Error::Kind)};
        let count=usize::from(word(data,2)?);if count==0 {return Err(Error::Count);}
        let items=view(data,4,count*stride)?;
        self.frames[self.depth]=Some(Frame{index,items,stride,position:0,branch});self.depth+=1;Ok(())
    }
    fn step(&mut self)->Result<Option<Key<'a>>,Error> {
        while self.depth>0 {
            self.budget.spend()?;
            let frame=self.frames[self.depth-1].as_mut().unwrap();
            if frame.position==frame.items.len() {
                self.depth-=1;self.frames[self.depth]=None;continue;
            }
            let at=frame.position;let index=dword(frame.items,at)?;
            for prior in (0..at).step_by(frame.stride) {
                self.budget.spend()?;if dword(frame.items,prior)?==index {return Err(Error::Cycle);}
            }
            frame.position+=frame.stride;
            if frame.branch {self.push(index)?;continue;}
            if self.remaining==0 {return Err(Error::Count);}
            let key=Key::open(self.owner.hive,index,&mut self.budget)?;
            if index==self.owner.index || key.parent_cell()!=Some(self.owner.index) {return Err(Error::Cycle);}
            self.remaining-=1;return Ok(Some(key));
        }
        if self.remaining!=0 {Err(Error::Count)}else{Ok(None)}
    }
}
impl<'a> Iterator for Subkeys<'a> {
    type Item=Result<Key<'a>,Error>;
    fn next(&mut self)->Option<Self::Item> {
        if self.done {return None;}
        match self.step() {Ok(Some(key))=>Some(Ok(key)),Ok(None)=>{self.done=true;None},Err(e)=>{self.done=true;Some(Err(e))}}
    }
}
impl FusedIterator for Subkeys<'_> {}
