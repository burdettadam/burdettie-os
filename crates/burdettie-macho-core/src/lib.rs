//! Read-only Mach-O metadata. No I/O, runtime policy or process state.
#![no_std]
#![forbid(unsafe_code)]

mod fat;
pub mod mapping;
mod thin;
pub use fat::{is_fat, Candidate, Universal};
pub use thin::{Command, Header, Image, Section, Segment, Symbol};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Error {
    BadMagic(u32),
    Truncated { needed: usize, available: usize },
    TableTooLarge,
    InvalidSlice(usize),
    InvalidCommands,
    ShortCommand(u32),
    InvalidSegment,
    InvalidLayout,
    FileRange,
    Address32,
    TooManySegments,
    InvalidPath,
    TruncatedCommand,
    TruncatedThread,
    InvalidThread,
    InvalidSymbols,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Mach-O metadata error: {self:?}")
    }
}
impl core::error::Error for Error {}

fn prefix<const N: usize>(data: &[u8]) -> Result<[u8; N], Error> {
    data.first_chunk().copied().ok_or(Error::Truncated {
        needed: N,
        available: data.len(),
    })
}
