//! Low-level byte reader for Mach-O binary parsing.

use crate::ParseError;

use macho_types::segment::VmProt;
use macho_types::*;

pub(super) struct Reader<'a> {
    data: &'a [u8],
    pub(super) pos: usize,
    big_endian: bool,
}

impl<'a> Reader<'a> {
    pub(super) fn new(data: &'a [u8], big_endian: bool) -> Self {
        Self {
            data,
            pos: 0,
            big_endian,
        }
    }

    pub(super) fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    pub(super) fn read_bytes(&mut self, n: usize) -> Result<&'a [u8], ParseError> {
        if self.remaining() < n {
            return Err(ParseError::UnexpectedEof {
                offset: self.pos,
                needed: n,
                available: self.remaining(),
            });
        }
        let slice = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(slice)
    }

    fn integer<const N: usize>(&mut self) -> Result<[u8; N], ParseError> {
        let mut bytes = [0; N];
        bytes.copy_from_slice(self.read_bytes(N)?);
        if self.big_endian {
            bytes.reverse()
        }
        Ok(bytes)
    }

    pub(super) fn read_u32(&mut self) -> Result<u32, ParseError> {
        Ok(u32::from_le_bytes(self.integer()?))
    }
    pub(super) fn read_u64(&mut self) -> Result<u64, ParseError> {
        Ok(u64::from_le_bytes(self.integer()?))
    }

    pub(super) fn read_dylib_ref(&mut self) -> Result<DylibRef, ParseError> {
        let name_offset = self.read_u32()? as usize;
        let timestamp = self.read_u32()?;
        let current_version = self.read_u32()?;
        let compatibility_version = self.read_u32()?;

        let name = self.string(name_offset)?;
        Ok(DylibRef {
            name,
            compatibility_version,
            current_version,
            timestamp,
        })
    }

    pub(super) fn read_lc_string(&mut self) -> Result<String, ParseError> {
        let str_offset = self.read_u32()? as usize;
        self.string(str_offset)
    }

    fn string(&self, offset: usize) -> Result<String, ParseError> {
        let bytes = self
            .data
            .get(offset..)
            .filter(|_| offset >= self.pos)
            .ok_or_else(|| ParseError::Other("string offset outside command payload".into()))?;
        let end = bytes
            .iter()
            .position(|&b| b == 0)
            .ok_or_else(|| ParseError::Other("unterminated load command string".into()))?;
        std::str::from_utf8(&bytes[..end])
            .map(str::to_owned)
            .map_err(|source| ParseError::InvalidUtf8 {
                context: "load command string",
                source,
            })
    }
}

pub(super) fn segment(s: &burdettie_macho_core::Segment<'_>) -> Result<Segment, ParseError> {
    fn name(bytes: &[u8]) -> Result<String, ParseError> {
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|source| ParseError::InvalidUtf8 {
                context: "fixed string",
                source,
            })
    }
    let sections = s
        .sections()
        .map(|v| {
            Ok(Section {
                sectname: name(v.name)?,
                segname: name(v.segment_name)?,
                addr: v.addr,
                size: v.size,
                offset: v.offset,
                align: v.align,
                reloff: v.reloff,
                nreloc: v.nreloc,
                flags: v.flags,
                reserved1: v.reserved1,
                reserved2: v.reserved2,
            })
        })
        .collect::<Result<Vec<_>, ParseError>>()?;
    Ok(Segment {
        name: name(s.name)?,
        vmaddr: s.vmaddr,
        vmsize: s.vmsize,
        fileoff: s.fileoff,
        filesize: s.filesize,
        maxprot: VmProt::from_bits_truncate(s.maxprot),
        initprot: VmProt::from_bits_truncate(s.initprot),
        nsects: u32::try_from(sections.len())
            .map_err(|_| burdettie_macho_core::Error::InvalidSegment)?,
        flags: s.flags,
        sections,
    })
}
