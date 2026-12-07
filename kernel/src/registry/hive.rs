// SPDX-License-Identifier: GPL-3.0-or-later
//! Read-only REGF access adapted from licensed ReactOS and public format data.
//! See licenses/reactos/NOTICE.md for revision, authorship and adaptation scope.
//! The former inherited implementation is replaced, not reattributed in place.
mod reader;
mod data;
pub use reader::{Error, Header, Hive, Key, Name, Units, Value, Values, Subkeys,
    MAX_HIVE_BYTES, MAX_CELLS, MAX_VISITS, MAX_INDEX_DEPTH, header_checksum};
pub use data::{Chunks, Data, FileValue, FileValues};
#[cfg(test)]
mod tests;
