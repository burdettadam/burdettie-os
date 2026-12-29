use crate::{
    mapping::{Extent, Span},
    prefix, Error,
};
use object::{
    macho,
    read::macho::{LoadCommandData, LoadCommandIterator, MachHeader},
    Endian, Endianness as Order,
};

#[derive(Clone, Copy, Debug)]
pub struct Header {
    /// Magic interpreted as little-endian to preserve Burdettie's report format.
    pub magic: u32,
    pub cpu: u32,
    pub subtype: u32,
    pub file_type: u32,
    pub count: u32,
    pub command_bytes: u32,
    pub flags: u32,
    pub reserved: Option<u32>,
    pub big_endian: bool,
}

impl Header {
    /// Byte offset of the first command within the selected thin image.
    pub fn command_offset(self) -> usize {
        if self.reserved.is_some() {
            size_of::<macho::MachHeader64<Order>>()
        } else {
            size_of::<macho::MachHeader32<Order>>()
        }
    }
}

/// Only the header and declared command area need to be present.
/// Iterate commands to completion to check every frame.
pub struct Image<'a> {
    header: Header,
    commands: LoadCommandIterator<'a, Order>,
    area: &'a [u8],
    order: Order,
}

impl<'a> Image<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        let magic = u32::from_le_bytes(prefix(bytes)?);
        match magic {
            macho::MH_MAGIC | macho::MH_CIGAM => {
                Self::read::<macho::MachHeader32<Order>>(bytes, magic)
            }
            macho::MH_MAGIC_64 | macho::MH_CIGAM_64 => {
                Self::read::<macho::MachHeader64<Order>>(bytes, magic)
            }
            _ => Err(Error::BadMagic(magic)),
        }
    }

    fn read<H: MachHeader<Endian = Order>>(bytes: &'a [u8], magic: u32) -> Result<Self, Error> {
        let h = H::parse(bytes, 0).map_err(|_| Error::Truncated {
            needed: size_of::<H>(),
            available: bytes.len(),
        })?;
        let e = h.endian().map_err(|_| Error::BadMagic(magic))?;
        let count = h.ncmds(e);
        let command_bytes = h.sizeofcmds(e);
        if count > command_bytes / 8 || (count == 0 && command_bytes != 0) {
            return Err(Error::InvalidCommands);
        }
        let commands = h.load_commands(e, bytes, 0).map_err(|_| Error::Truncated {
            needed: command_bytes as usize,
            available: bytes.len() - size_of::<H>(),
        })?;
        let area = &bytes[size_of::<H>()..][..command_bytes as usize];
        let reserved = if h.is_type_64() {
            Some(e.read_u32(prefix(&bytes[28..])?))
        } else {
            None
        };
        Ok(Self {
            commands,
            area,
            order: e,
            header: Header {
                magic,
                cpu: h.cputype(e).0,
                subtype: h.cpusubtype(e).0,
                file_type: h.filetype(e).0,
                count,
                command_bytes,
                flags: h.flags(e).0,
                reserved,
                big_endian: h.is_big_endian(),
            },
        })
    }

    pub fn header(&self) -> Header {
        self.header
    }

    /// Validate every loader record and compute the unslid reservation.
    /// `slice_size` is the backing length of this image, even when only
    /// metadata was supplied to `parse`. The consumer sets the segment
    /// budget and alignment. An image with no mapped segments returns 0..0.
    pub fn loader_span(
        &self,
        slice_size: u64,
        alignment: u64,
        segment_limit: usize,
    ) -> Result<core::ops::Range<u64>, Error> {
        if !alignment.is_power_of_two() {
            return Err(Error::InvalidLayout);
        }
        if self.header.command_offset() as u64 + self.area.len() as u64 > slice_size {
            return Err(Error::FileRange);
        }
        let mut span = Span::default();
        let mut count = 0;
        for command in self.commands() {
            let Some(s) = command?.check_loader_record()? else {
                continue;
            };
            let extent = Extent {
                address: s.vmaddr,
                size: s.vmsize,
                offset: s.fileoff,
                file_size: s.filesize,
            };
            // Even skipped segments must point inside the selected slice.
            extent.check_file_range(slice_size)?;
            // A narrow segment's two u32 fields can be added in u64.
            if self.header.reserved.is_none() && s.vmaddr + s.vmsize > 1u64 << 32 {
                return Err(Error::Address32);
            }
            // Debug-only segments can have file data but no VM coverage.
            if s.vmsize == 0 || s.name == b"__PAGEZERO" {
                continue;
            }
            span.include(extent, slice_size)?;
            count += 1;
            if count > segment_limit {
                return Err(Error::TooManySegments);
            }
        }
        if count == 0 {
            Ok(0..0)
        } else {
            span.reservation(alignment)
        }
    }

    pub fn commands(&self) -> impl Iterator<Item = Result<Command<'a>, Error>> + '_ {
        let mut rest = self.area;
        self.commands.enumerate().map(move |(i, result)| {
            let cmd = result.map_err(|_| {
                // Preserve the public short-command diagnostic on failure.
                if let Some(size) = rest.get(4..8).and_then(|b| b.first_chunk()) {
                    let n = self.order.read_u32(*size);
                    if n < 8 {
                        return Error::ShortCommand(n);
                    }
                }
                Error::InvalidCommands
            })?;
            rest = &rest[cmd.raw_data().len()..];
            if i + 1 == self.header.count as usize && !rest.is_empty() {
                // A shortened final thread record leaves its missing words
                // outside cmdsize. Keep this distinct from generic padding.
                if cmd.cmd() == macho::LC_UNIXTHREAD && check_thread(cmd, self.order).is_err() {
                    return Err(Error::TruncatedThread);
                }
                return Err(Error::InvalidCommands);
            }
            Ok(Command(cmd, self.order, self.header.reserved.is_some()))
        })
    }
}

#[derive(Clone, Copy)]
pub struct Command<'a>(LoadCommandData<'a, Order>, Order, bool);
impl<'a> Command<'a> {
    pub fn kind(self) -> u32 {
        self.0.cmd().0
    }
    pub fn size(self) -> u32 {
        self.0.cmdsize()
    }
    pub fn bytes(self) -> &'a [u8] {
        self.0.raw_data()
    }
    pub fn offset(self) -> u64 {
        self.0.offset()
    }
    /// Decode either segment width, bounding sections by this command.
    pub fn segment(self) -> Result<Segment<'a>, Error> {
        if let Some((s, data)) = self.0.segment_32().map_err(|_| Error::InvalidSegment)? {
            return segment(s, data, self.1, Sections::Narrow);
        }
        if let Some((s, data)) = self.0.segment_64().map_err(|_| Error::InvalidSegment)? {
            return segment(s, data, self.1, Sections::Wide);
        }
        Err(Error::InvalidSegment)
    }
}

enum Sections<'a> {
    Narrow(&'a [macho::Section32<Order>]),
    Wide(&'a [macho::Section64<Order>]),
}
pub struct Segment<'a> {
    pub name: &'a [u8],
    pub vmaddr: u64,
    pub vmsize: u64,
    pub fileoff: u64,
    pub filesize: u64,
    pub maxprot: u32,
    pub initprot: u32,
    pub flags: u32,
    order: Order,
    sections: Sections<'a>,
}
fn segment<'a, S: object::read::macho::Segment<Endian = Order>>(
    s: &'a S,
    data: &'a [u8],
    e: Order,
    wrap: impl FnOnce(&'a [S::Section]) -> Sections<'a>,
) -> Result<Segment<'a>, Error> {
    let sections = s.sections(e, data).map_err(|_| Error::InvalidSegment)?;
    Ok(Segment {
        name: s.name(),
        vmaddr: s.vmaddr(e).into(),
        vmsize: s.vmsize(e).into(),
        fileoff: s.fileoff(e).into(),
        filesize: s.filesize(e).into(),
        maxprot: s.maxprot(e).0,
        initprot: s.initprot(e).0,
        flags: s.flags(e).0,
        order: e,
        sections: wrap(sections),
    })
}

pub struct Section<'a> {
    pub name: &'a [u8],
    pub segment_name: &'a [u8],
    pub addr: u64,
    pub size: u64,
    pub offset: u32,
    pub align: u32,
    pub reloff: u32,
    pub nreloc: u32,
    pub flags: u32,
    pub reserved1: u32,
    pub reserved2: u32,
    pub reserved3: u32,
}
impl<'a> Segment<'a> {
    pub fn sections(&self) -> impl ExactSizeIterator<Item = Section<'a>> + '_ {
        let n = match self.sections {
            Sections::Narrow(a) => a.len(),
            Sections::Wide(a) => a.len(),
        };
        (0..n).map(move |i| match self.sections {
            Sections::Narrow(a) => section(&a[i], self.order),
            Sections::Wide(a) => section(&a[i], self.order),
        })
    }
}
fn section(s: &impl object::read::macho::Section<Endian = Order>, e: Order) -> Section<'_> {
    Section {
        name: s.name(),
        segment_name: s.segment_name(),
        addr: s.addr(e).into(),
        size: s.size(e).into(),
        offset: s.offset(e),
        align: s.align(e),
        reloff: s.reloff(e),
        nreloc: s.nreloc(e),
        flags: s.flags(e).0,
        reserved1: s.reserved1(e),
        reserved2: s.reserved2(e),
        reserved3: s.reserved3(e),
    }
}

/// A symbol from an LC_SYMTAB command, retaining the original name bytes.
pub struct Symbol<'a> {
    pub name: Option<&'a [u8]>,
    pub kind: u8,
    pub section: u8,
    pub desc: u16,
    pub value: u64,
}

impl Command<'_> {
    /// Supply the complete thin slice. Symbol offsets are slice-relative.
    pub fn visit_symbols<'a>(
        self,
        bytes: &'a [u8],
        mut visit: impl FnMut(Symbol<'a>),
    ) -> Result<(), Error> {
        let cmd = self
            .0
            .symtab()
            .map_err(|_| Error::InvalidSymbols)?
            .ok_or(Error::InvalidSymbols)?;
        if self.2 {
            symbols::<macho::MachHeader64<Order>>(cmd, self.1, bytes, &mut visit)
        } else {
            symbols::<macho::MachHeader32<Order>>(cmd, self.1, bytes, &mut visit)
        }
    }
}

fn symbols<'a, H: MachHeader<Endian = Order>>(
    cmd: &macho::SymtabCommand<Order>,
    order: Order,
    bytes: &'a [u8],
    visit: &mut impl FnMut(Symbol<'a>),
) -> Result<(), Error> {
    use object::read::macho::Nlist;
    let table = cmd
        .symbols::<H, _>(order, bytes)
        .map_err(|_| Error::InvalidSymbols)?;
    for row in table.iter() {
        visit(Symbol {
            name: table.symbol_name(order, row).ok(),
            kind: row.n_type().0,
            section: row.n_sect(),
            desc: row.n_desc(order).0,
            value: row.n_value(order).into(),
        });
    }
    Ok(())
}

impl<'a> Command<'a> {
    /// Check the payloads used by an executable loader. Retain opaque commands
    /// for dyld. CPU-specific thread flavors remain a backend decision.
    pub fn check_loader_record(self) -> Result<Option<Segment<'a>>, Error> {
        use object::read::macho::LoadCommandVariant as V;
        let short = Error::TruncatedCommand;
        if !self.size().is_multiple_of(if self.2 { 8 } else { 4 }) {
            return Err(Error::InvalidCommands);
        }
        match self.0.cmd() {
            macho::LC_SEGMENT | macho::LC_SEGMENT_64 => {
                if (self.0.cmd() == macho::LC_SEGMENT_64) != self.2 {
                    return Err(Error::InvalidSegment);
                }
                return self.segment().map(Some);
            }
            macho::LC_LOAD_DYLINKER => {
                let V::LoadDylinker(d) = self.0.variant().map_err(|_| short)? else {
                    return Err(Error::InvalidPath);
                };
                if (d.name.offset.get(self.1) as usize) < size_of_val(d)
                    || self
                        .0
                        .string(self.1, d.name)
                        .map_err(|_| Error::InvalidPath)?
                        .is_empty()
                {
                    return Err(Error::InvalidPath);
                }
            }
            macho::LC_UNIXTHREAD => {
                check_thread(self.0, self.1)?;
            }
            macho::LC_MAIN
            | macho::LC_UUID
            | macho::LC_VERSION_MIN_MACOSX
            | macho::LC_VERSION_MIN_IPHONEOS
            | macho::LC_VERSION_MIN_TVOS
            | macho::LC_VERSION_MIN_WATCHOS => {
                self.0.variant().map_err(|_| short)?;
            }
            macho::LC_BUILD_VERSION => {
                self.0.build_version(self.1).map_err(|_| short)?;
            }
            _ => {}
        }
        Ok(None)
    }
}

/// Bound the initial thread state. The architecture backend still checks
/// its flavor, required register count and program counter.
fn check_thread(cmd: LoadCommandData<'_, Order>, order: Order) -> Result<(), Error> {
    let short = Error::TruncatedThread;
    let (_, words) = cmd.unix_thread().map_err(|_| short)?.ok_or(short)?;
    let count = words.get(4..8).and_then(|b| b.first_chunk()).ok_or(short)?;
    if order.read_u32(*count) as usize > (words.len() - 8) / 4 {
        return Err(Error::InvalidThread);
    }
    Ok(())
}
