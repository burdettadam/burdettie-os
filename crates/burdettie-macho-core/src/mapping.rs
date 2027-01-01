//! Checked address calculations only. Consumers choose placement and permissions.
use crate::Error;
use core::ops::Range;

fn round(end: u64, page: u64) -> Result<u64, Error> {
    end.checked_next_multiple_of(page)
        .ok_or(Error::InvalidLayout)
}

/// Unslid segment byte ranges. Offsets are relative to the selected image.
#[derive(Debug, Clone, Copy)]
pub struct Extent {
    pub address: u64,
    pub size: u64,
    pub offset: u64,
    pub file_size: u64,
}
impl Extent {
    pub(crate) fn check_file_range(self, image_size: u64) -> Result<(), Error> {
        if self.offset > image_size || self.file_size > image_size - self.offset {
            return Err(Error::FileRange);
        }
        Ok(())
    }

    pub fn validate(self, image_size: u64) -> Result<u64, Error> {
        if self.file_size > self.size {
            return Err(Error::InvalidLayout);
        }
        if self.file_size != 0 {
            self.check_file_range(image_size)?;
        }
        self.address
            .checked_add(self.size)
            .ok_or(Error::InvalidLayout)
    }

    /// Compute actual page coverage after placement. A tail alignment of 1
    /// preserves byte-precise VM ends, including shared host pages.
    pub fn layout(
        self,
        image_size: u64,
        image_offset: u64,
        host_page: u64,
        tail_alignment: u64,
    ) -> Result<Layout, Error> {
        if !host_page.is_power_of_two() || !tail_alignment.is_power_of_two() || self.size == 0 {
            return Err(Error::InvalidLayout);
        }
        let end = round(self.validate(image_size)?, tail_alignment)?;
        let start = self.address & !(host_page - 1);
        let limit = round(end, host_page)?;
        let file_offset = image_offset
            .checked_add(self.offset)
            .ok_or(Error::InvalidLayout)?;
        file_offset
            .checked_add(self.file_size)
            .ok_or(Error::InvalidLayout)?;
        let copy = start != self.address
            || (self.file_size != 0 && !file_offset.is_multiple_of(host_page));
        let tail = self.address + self.file_size;
        let first_anon = round(tail, host_page)?;
        let zero_end = if self.file_size == self.size {
            tail
        } else if copy {
            end
        } else {
            first_anon.min(end)
        };
        Ok(Layout {
            end,
            pages: start..limit,
            file_offset,
            copy,
            zero: tail..zero_end,
            anonymous: first_anon..limit,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub end: u64,
    pub pages: Range<u64>,
    pub file_offset: u64,
    /// Misaligned file or VM start requires a copy into anonymous pages.
    pub copy: bool,
    pub zero: Range<u64>,
    /// Whole anonymous pages following a direct mapping. For copy mappings
    /// the consumer instead allocates all of `pages` anonymously.
    pub anonymous: Range<u64>,
}

/// Bounds of nonempty regions, independent of command ordering.
#[derive(Default, Debug)]
pub struct Span(Option<Range<u64>>);
impl Span {
    pub fn include(&mut self, extent: Extent, image_size: u64) -> Result<(), Error> {
        let end = extent.validate(image_size)?;
        if extent.size == 0 {
            return Ok(());
        }
        let range = self.0.get_or_insert(extent.address..end);
        range.start = range.start.min(extent.address);
        range.end = range.end.max(end);
        Ok(())
    }
    pub fn reservation(&self, alignment: u64) -> Result<Range<u64>, Error> {
        if !alignment.is_power_of_two() {
            return Err(Error::InvalidLayout);
        }
        let r = self.0.as_ref().ok_or(Error::InvalidLayout)?;
        let len = round(r.end - r.start, alignment)?;
        Ok(r.start..r.start.checked_add(len).ok_or(Error::InvalidLayout)?)
    }
}

/// A half-open interval of pages with consumer-supplied permission bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    pub start: u64,
    pub end: u64,
    pub bits: u32,
}

/// Union overlapping permissions and coalesce adjacent equal runs. Advance
/// between segment boundaries, without allocating a record per virtual page.
pub fn protection_runs(ranges: &[Run]) -> impl Iterator<Item = Run> + '_ {
    // Load commands usually arrive in VM address order. Avoid rescanning
    // expired prefixes and stop at the first future start on that path.
    // Unordered inputs retain the general sweep; no ordering is required.
    let ordered = ranges.len() >= 8 && ranges.windows(2).all(|w| w[0].start <= w[1].start);
    let mut first = 0;
    let mut next = if ordered {
        ranges.first().map(|r| r.start)
    } else {
        ranges.iter().map(|r| r.start).min()
    };
    let mut current: Option<Run> = None;
    core::iter::from_fn(move || {
        while let Some(start) = next {
            let mut bits = None;
            next = None;
            if ordered {
                while first < ranges.len() && ranges[first].end <= start {
                    first += 1;
                }
                for r in &ranges[first..] {
                    if r.start > start {
                        if next.is_none_or(|n| r.start < n) {
                            next = Some(r.start);
                        }
                        break;
                    }
                    if start < r.end {
                        bits = Some(bits.unwrap_or(0) | r.bits);
                        if next.is_none_or(|n| r.end < n) {
                            next = Some(r.end);
                        }
                    }
                }
            } else {
                for r in ranges {
                    if r.start <= start && start < r.end {
                        bits = Some(bits.unwrap_or(0) | r.bits);
                    }
                    for bound in [r.start, r.end] {
                        if bound > start && next.is_none_or(|n| bound < n) {
                            next = Some(bound);
                        }
                    }
                }
            }
            if let (Some(bits), Some(end)) = (bits, next) {
                if let Some(prev) = &mut current {
                    if prev.end == start && prev.bits == bits {
                        prev.end = end;
                        continue;
                    }
                }
                if let Some(done) = current.replace(Run { start, end, bits }) {
                    return Some(done);
                }
            }
        }
        current.take()
    })
}
