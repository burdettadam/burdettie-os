use crate::{prefix, Error};
use object::{macho::*, pod, read::macho::FatArch, BigEndian};

/// Raw CPU words preserve subtype capabilities and unknown guest architectures.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Candidate {
    pub index: usize,
    pub cpu: u32,
    pub subtype: u32,
    pub offset: u64,
    pub size: u64,
    pub align: u32,
}

impl Candidate {
    /// Resolve a candidate against a full file, checking the host width again.
    pub fn data(self, bytes: &[u8]) -> Result<&[u8], Error> {
        let invalid = Error::InvalidSlice(self.index);
        let start = usize::try_from(self.offset).map_err(|_| invalid)?;
        let size = usize::try_from(self.size).map_err(|_| invalid)?;
        bytes
            .get(start..)
            .and_then(|tail| tail.get(..size))
            .ok_or(invalid)
    }
}

pub fn is_fat(bytes: &[u8]) -> bool {
    matches!(
        prefix(bytes).map(u32::from_be_bytes),
        Ok(FAT_MAGIC | FAT_CIGAM | FAT_MAGIC_64 | FAT_CIGAM_64)
    )
}

#[derive(Clone, Copy)]
enum Rows<'a> {
    Narrow(&'a [FatArch32]),
    Wide(&'a [FatArch64]),
}

/// The caller may provide just the table, independently of the backing length.
#[derive(Clone, Copy)]
pub struct Universal<'a> {
    magic: u32,
    rows: Rows<'a>,
    table_end: u64,
    file_len: u64,
}

impl<'a> Universal<'a> {
    /// Supply the consumer's limit (64 for mldr). No row allocation is made.
    pub fn parse(bytes: &'a [u8], file_len: u64, limit: usize) -> Result<Self, Error> {
        let magic = u32::from_be_bytes(prefix(bytes)?);
        let width = match magic {
            FAT_MAGIC | FAT_CIGAM => size_of::<FatArch32>(),
            FAT_MAGIC_64 | FAT_CIGAM_64 => size_of::<FatArch64>(),
            _ => return Err(Error::BadMagic(magic)),
        };
        let (header, rest) = pod::from_bytes::<FatHeader>(bytes).map_err(|_| Error::Truncated {
            needed: size_of::<FatHeader>(),
            available: bytes.len(),
        })?;
        let count = normalize(header.nfat_arch.get(BigEndian), magic) as usize;
        if count > limit {
            return Err(Error::TableTooLarge);
        }
        let end = count
            .checked_mul(width)
            .and_then(|n| n.checked_add(size_of::<FatHeader>()))
            .ok_or(Error::TableTooLarge)?;
        if end > bytes.len() || end as u64 > file_len {
            return Err(Error::Truncated {
                needed: end,
                available: bytes
                    .len()
                    .min(usize::try_from(file_len).unwrap_or(usize::MAX)),
            });
        }
        let rows = match magic {
            FAT_MAGIC | FAT_CIGAM => Rows::Narrow(
                pod::slice_from_bytes(rest, count)
                    .map_err(|_| Error::TableTooLarge)?
                    .0,
            ),
            _ => Rows::Wide(
                pod::slice_from_bytes(rest, count)
                    .map_err(|_| Error::TableTooLarge)?
                    .0,
            ),
        };
        Ok(Self {
            magic,
            rows,
            table_end: end as u64,
            file_len,
        })
    }

    pub fn magic(&self) -> u32 {
        self.magic
    }

    /// Select the first candidate at the lowest caller-defined rank.
    /// A missing rank excludes a CPU. Validate all rows even after a match.
    /// Consumers requiring lenient row handling should use candidates directly.
    pub fn select<K: Ord>(
        &self,
        mut rank: impl FnMut(Candidate) -> Option<K>,
    ) -> Result<Option<Candidate>, Error> {
        let mut best = None;
        for row in self.candidates() {
            let row = row?;
            if let Some(key) = rank(row) {
                if best.as_ref().is_none_or(|(old, _)| key < *old) {
                    best = Some((key, row));
                }
            }
        }
        Ok(best.map(|(_, row)| row))
    }

    /// Preserve source order and individual invalid rows. A strict inspector
    /// can collect Results while a runtime can skip unusable candidates.
    pub fn candidates(&self) -> impl ExactSizeIterator<Item = Result<Candidate, Error>> + '_ {
        let count = match self.rows {
            Rows::Narrow(a) => a.len(),
            Rows::Wide(a) => a.len(),
        };
        (0..count).map(move |index| {
            let row = match self.rows {
                Rows::Narrow(rows) => candidate(index, &rows[index], self.magic),
                Rows::Wide(rows) => candidate(index, &rows[index], self.magic),
            };
            if row.size == 0
                || row.offset < self.table_end
                || row.offset > self.file_len
                || row.size > self.file_len - row.offset
            {
                Err(Error::InvalidSlice(index))
            } else {
                Ok(row)
            }
        })
    }
}

// object exposes canonical big-endian architecture records. Reverse only
// swapped fields. The narrow file_range result is already zero-extended.
fn normalize(x: u32, magic: u32) -> u32 {
    if matches!(magic, FAT_CIGAM | FAT_CIGAM_64) {
        x.swap_bytes()
    } else {
        x
    }
}
fn candidate(index: usize, row: &impl FatArch, magic: u32) -> Candidate {
    let word = |x: u64| match magic {
        FAT_CIGAM => x.swap_bytes() >> 32,
        FAT_CIGAM_64 => x.swap_bytes(),
        _ => x,
    };
    let (offset, size) = row.file_range();
    Candidate {
        index,
        cpu: normalize(row.cputype().0, magic),
        subtype: normalize(row.cpusubtype().0, magic),
        offset: word(offset),
        size: word(size),
        align: normalize(row.align(), magic),
    }
}
