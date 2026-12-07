//! Native value-information layouts adapted from the existing registry writer.
//! The retained immutable value is the source for every copied output window.
use super::{
    Error,
    hive::{Error as HiveError, FileValue},
};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Class {
    Basic,
    Full,
    Partial,
    FullAlign64,
    PartialAlign64,
}
impl Class {
    pub fn from_raw(value: u32) -> Option<Self> {
        match value {
            0 => Some(Self::Basic),
            1 => Some(Self::Full),
            2 => Some(Self::Partial),
            3 => Some(Self::FullAlign64),
            4 => Some(Self::PartialAlign64),
            _ => None,
        }
    }
}
pub struct Information<'a> {
    value: FileValue<'a>,
    class: Class,
    header: usize,
    data_offset: usize,
    needed: usize,
    prefix: [u8; 20],
}
impl<'a> Information<'a> {
    pub fn new(value: FileValue<'a>, class: Class) -> Result<Self, Error> {
        let name = value.name().len().checked_mul(2).ok_or(Error::Capacity)?;
        let header = match class {
            Class::Basic | Class::Partial => 12,
            Class::Full | Class::FullAlign64 => 20,
            Class::PartialAlign64 => 8,
        };
        let data_offset = if matches!(class, Class::Full | Class::FullAlign64) {
            let end = header + name;
            if value.data().is_empty() {
                end
            } else {
                (end + 7) & !7
            }
        } else {
            header
        };
        let needed = if class == Class::Basic {
            header + name
        } else {
            data_offset + value.data().len()
        };
        if needed > u32::MAX as usize {
            return Err(Error::Capacity);
        }
        let mut prefix = [0; 20];
        let kind_at = if class == Class::PartialAlign64 { 0 } else { 4 };
        prefix[kind_at..kind_at + 4].copy_from_slice(&value.kind().to_le_bytes());
        match class {
            Class::Basic => prefix[8..12].copy_from_slice(&(name as u32).to_le_bytes()),
            Class::Full | Class::FullAlign64 => {
                prefix[8..12].copy_from_slice(
                    &(if value.data().is_empty() {
                        u32::MAX
                    } else {
                        data_offset as u32
                    })
                    .to_le_bytes(),
                );
                prefix[12..16].copy_from_slice(&(value.data().len() as u32).to_le_bytes());
                prefix[16..20].copy_from_slice(&(name as u32).to_le_bytes());
            }
            Class::Partial => {
                prefix[8..12].copy_from_slice(&(value.data().len() as u32).to_le_bytes())
            }
            Class::PartialAlign64 => {
                prefix[4..8].copy_from_slice(&(value.data().len() as u32).to_le_bytes())
            }
        }
        Ok(Self {
            value,
            class,
            header,
            data_offset,
            needed,
            prefix,
        })
    }
    pub fn needed(&self) -> u32 {
        self.needed as u32
    }
    pub fn write_length(&self, supplied: usize) -> usize {
        if supplied < self.header {
            0
        } else {
            supplied.min(self.needed)
        }
    }
    pub fn status(&self, supplied: usize) -> u32 {
        if supplied < self.header {
            0xc0000023
        } else if supplied < self.needed {
            0x80000005
        } else {
            0
        }
    }
    pub fn copy_window(
        &self,
        supplied: usize,
        offset: usize,
        output: &mut [u8],
    ) -> Result<usize, HiveError> {
        let count = output
            .len()
            .min(self.write_length(supplied).saturating_sub(offset));
        let output = &mut output[..count];
        output.fill(0);
        for (index, target) in output.iter_mut().enumerate() {
            let at = offset + index;
            if at < self.header {
                *target = self.prefix[at];
            } else if matches!(self.class, Class::Basic | Class::Full | Class::FullAlign64) {
                let name_at = at - self.header;
                let name_bytes = self.value.name().len() * 2;
                let written_name = (self.write_length(supplied) - self.header).min(name_bytes) & !1;
                if name_at < written_name {
                    *target = self
                        .value
                        .name()
                        .units()
                        .nth(name_at / 2)
                        .unwrap()
                        .to_le_bytes()[name_at & 1];
                }
            }
        }
        if self.class != Class::Basic && offset + count > self.data_offset {
            let left = offset.max(self.data_offset);
            let start = left - self.data_offset;
            self.value
                .data()
                .copy_window(start, &mut output[left - offset..])?;
        }
        Ok(count)
    }
}
