//! Sector transport contract; filesystem code owns names and transactions.
pub const SECTOR: usize = 512;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Absent,
    Unsupported,
    Range,
    Timeout,
    Device,
    Corrupt,
    Full,
    Missing,
    Duplicate,
    Poisoned,
}
pub trait Block {
    fn sectors(&self) -> u64;
    fn read(&mut self, sector: u64, output: &mut [u8; SECTOR]) -> Result<(), Error>;
    fn write(&mut self, sector: u64, input: &[u8; SECTOR]) -> Result<(), Error>;
    fn flush(&mut self) -> Result<(), Error>;
}
