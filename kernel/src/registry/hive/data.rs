// SPDX-License-Identifier: GPL-3.0-or-later
// ReactOS FreeLoader registry.c value access model, GPL-2.0-or-later:
// Copyright (C) 2014 Timo Kreuzer; Copyright (C) 2022 George Bisoc.
// Rust adaptation Copyright (c) 2026 Patrik Nilsson.
// See licenses/reactos/NOTICE.md. Segments implement the cited public REGF
// specification; no CMLIB implementation or proprietary source is imported.
use core::iter::FusedIterator;
use super::{Hive,Key,Name,Error};
use super::reader::{Budget,SEGMENT_BYTES,MAX_CELLS,MAX_HIVE_BYTES,view,word,dword};

#[derive(Clone,Copy,Debug)]
enum Backing<'a> { Bytes(&'a [u8]), Segments {hive:Hive<'a>,list:&'a [u8]} }
#[derive(Clone,Copy,Debug)]
pub struct Data<'a> { backing:Backing<'a>,length:usize }
impl<'a> Data<'a> {
    fn bytes(bytes:&'a [u8])->Self {Self{backing:Backing::Bytes(bytes),length:bytes.len()}}
    fn open(hive:Hive<'a>,vk:&'a [u8],owners:[u32;3],budget:&mut Budget,segments:bool)->Result<Self,Error> {
        let encoded=dword(vk,4)?;let length=(encoded&0x7fff_ffff) as usize;
        if length>MAX_HIVE_BYTES {return Err(Error::Capacity);}
        if encoded>>31!=0 {
            if length>4 {return Err(Error::Geometry);}
            return Ok(Self::bytes(view(vk,8,length)?));
        }
        if length==0 {return Ok(Self::bytes(&[]));}
        if !segments && hive.header().minor>=4 && length>SEGMENT_BYTES {
            return Err(Error::Unsupported("segmented value data"));
        }
        let storage=dword(vk,8)?;
        if owners.contains(&storage) {return Err(Error::Cycle);}
        let data=hive.cell(storage,budget)?;
        if hive.header().minor<4 || length<=SEGMENT_BYTES {
            return Ok(Self::bytes(view(data,0,length)?));
        }
        if view(data,0,2)?!=b"db" {return Err(Error::Kind);}
        let count=usize::from(word(data,2)?);
        if count!=length.div_ceil(SEGMENT_BYTES) {return Err(Error::Count);}
        let index=dword(data,4)?;
        if index==storage || owners.contains(&index) {return Err(Error::Cycle);}
        let list=view(hive.cell(index,budget)?,0,count*4)?;
        // Validate every segment before returning a logical data object.
        for at in 0..count {
            let segment=dword(list,at*4)?;
            if owners.contains(&segment) || segment==storage || segment==index {return Err(Error::Cycle);}
            for prior in 0..at {
                budget.spend()?;if dword(list,prior*4)?==segment {return Err(Error::Cycle);}
            }
            let needed=(length-at*SEGMENT_BYTES).min(SEGMENT_BYTES);
            view(hive.cell(segment,budget)?,0,needed)?;
        }
        Ok(Self{backing:Backing::Segments{hive,list},length})
    }
    pub fn len(self)->usize {self.length}
    pub fn is_empty(self)->bool {self.length==0}
    pub fn as_slice(self)->Option<&'a [u8]> {
        match self.backing {Backing::Bytes(bytes)=>Some(bytes),Backing::Segments{..}=>None}
    }
    pub fn chunks(self)->Chunks<'a> {Chunks{data:self,offset:0,budget:Budget::new(),done:false}}
    pub fn copy_to(self,out:&mut [u8])->Result<usize,Error> {
        if out.len()<self.length {return Err(Error::Capacity);}
        self.copy_window(0,&mut out[..self.length])
    }
    pub fn copy_window(self,offset:usize,out:&mut [u8])->Result<usize,Error> {
        if offset>self.length {return Err(Error::Capacity);}
        let wanted=(self.length-offset).min(out.len());let mut written=0;let mut skip=offset;
        for bytes in self.chunks() {
            let bytes=bytes?;
            if skip>=bytes.len() {skip-=bytes.len();continue;}
            let count=(bytes.len()-skip).min(wanted-written);
            out[written..written+count].copy_from_slice(&bytes[skip..skip+count]);
            written+=count;skip=0;if written==wanted {break;}
        }
        Ok(written)
    }
}
#[derive(Clone,Debug)]
pub struct Chunks<'a> {data:Data<'a>,offset:usize,budget:Budget,done:bool}
impl<'a> Iterator for Chunks<'a> {
    type Item=Result<&'a [u8],Error>;
    fn next(&mut self)->Option<Self::Item> {
        if self.done || self.offset==self.data.length {return None;}
        let value=match self.data.backing {
            Backing::Bytes(bytes)=>{self.done=true;Ok(bytes)},
            Backing::Segments{hive,list}=>{
                let at=self.offset/SEGMENT_BYTES;let count=(self.data.length-self.offset).min(SEGMENT_BYTES);
                dword(list,at*4).and_then(|index|hive.cell(index,&mut self.budget)).and_then(|data|view(data,0,count))
            }
        };
        match value {Ok(bytes)=>self.offset+=bytes.len(),Err(_)=>self.done=true};Some(value)
    }
}
impl FusedIterator for Chunks<'_> {}

#[derive(Clone,Copy,Debug)]
pub struct FileValue<'a> {index:u32,name:Name<'a>,kind:u32,flags:u16,data:Data<'a>}
impl<'a> FileValue<'a> {
    fn open(owner:Key<'a>,list:u32,index:u32,budget:&mut Budget,segments:bool)->Result<Self,Error> {
        if index==owner.index || index==list {return Err(Error::Cycle);}
        let vk=owner.hive.cell(index,budget)?;view(vk,0,20)?;
        if &vk[..2]!=b"vk" {return Err(Error::Kind);}
        let flags=word(vk,16)?;
        let name=Name::open(view(vk,20,usize::from(word(vk,2)?))?,flags&1!=0)?;
        let data=Data::open(owner.hive,vk,[owner.index,list,index],budget,segments)?;
        Ok(Self{index,name,kind:dword(vk,12)?,flags,data})
    }
    pub fn cell(self)->u32 {self.index}
    pub fn name(self)->Name<'a> {self.name}
    pub fn kind(self)->u32 {self.kind}
    pub fn flags(self)->u16 {self.flags}
    pub fn data(self)->Data<'a> {self.data}
}
#[derive(Clone,Debug)]
pub struct FileValues<'a> {owner:Key<'a>,list_index:u32,list:&'a [u8],position:usize,budget:Budget,done:bool,segments:bool}
impl<'a> FileValues<'a> {
    pub(super) fn open(owner:Key<'a>)->Result<Self,Error> {
        let count=dword(owner.record,36)?;
        if count>MAX_CELLS {return Err(Error::Capacity);}
        let index=dword(owner.record,40)?;let mut budget=Budget::new();
        let list=if count==0 {&[][..]}else{
            if index==owner.index {return Err(Error::Cycle);}
            view(owner.hive.cell(index,&mut budget)?,0,count as usize*4)?
        };
        Ok(Self{owner,list_index:index,list,position:0,budget,done:false,segments:true})
    }
    pub(super) fn contiguous_only(mut self)->Self {self.segments=false;self}
}
impl<'a> Iterator for FileValues<'a> {
    type Item=Result<FileValue<'a>,Error>;
    fn next(&mut self)->Option<Self::Item> {
        if self.done || self.position==self.list.len() {return None;}
        let result=(||{
            let index=dword(self.list,self.position)?;
            for at in (0..self.position).step_by(4) {
                self.budget.spend()?;if dword(self.list,at)?==index {return Err(Error::Cycle);}
            }
            FileValue::open(self.owner,self.list_index,index,&mut self.budget,self.segments)
        })();
        self.position+=4;if result.is_err() {self.done=true;}Some(result)
    }
}
impl FusedIterator for FileValues<'_> {}
