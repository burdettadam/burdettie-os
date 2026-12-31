//! In-process segment mapping via MemoryMapper trait.
//!
//! Maps Mach-O segments into the current process address space using
//! the platform's MemoryMapper implementation. All segments (excluding
//! __PAGEZERO) are placed within a single contiguous allocation that
//! preserves their relative virtual address offsets. This is essential for PC-relative instructions
//! (e.g., `adrp` in ARM64 stubs) that reference data in other segments.
//!
//! Strategy:
//! 1. Compute the virtual address range [min_vmaddr, max_vmaddr+vmsize)
//!    across all non-PAGEZERO segments
//! 2. mmap one large anonymous RW region of that total size
//! 3. Copy each segment's file-backed data to the correct offset
//! 4. After fixups, call `protect()` to tighten per-segment permissions
//!    via `mprotect` sub-regions

use std::ptr;
use std::sync::Arc;

use macho_map::{protection_runs, MapRegion, MappingPlan, Run, Span};
use macho_types::segment::VmProt;
use platform_core::memory::MemoryMapper;
use platform_core::unwind::UnwindRegistry;
use platform_core::Protection;

use crate::ExecError;

/// A single mapped segment within the contiguous image region.
#[derive(Debug)]
pub struct MappedSegment {
    /// Segment name (e.g., "__TEXT").
    pub name: String,
    /// Base address of this segment within the contiguous region.
    pub base: *mut u8,
    /// Bytes from the segment start to its final host page boundary.
    pub size: usize,
    /// Original vmaddr from the Mach-O.
    pub vmaddr: u64,
    /// Declared protection from the segment command.
    pub protection: VmProt,
    /// File offset in the original binary.
    pub fileoff: u64,
    /// File size copied into the mapping.
    pub filesize: u64,
}

/// A fully mapped Mach-O image in the current process.
///
/// All segments share a single contiguous mmap allocation, preserving
/// their relative virtual address layout. This ensures PC-relative
/// instructions (adrp, b, bl) between segments work correctly.
///
/// The image is unmapped on drop.
pub struct MappedImage {
    /// Mapped segments (in order from MappingPlan, excluding PAGEZERO).
    pub segments: Vec<MappedSegment>,
    /// ASLR slide: actual base minus the binary's lowest vmaddr.
    pub slide: i64,
    /// Base of the contiguous allocation (for unmap on drop).
    alloc_base: *mut u8,
    /// Total size of the contiguous allocation (for unmap on drop).
    alloc_size: usize,
    /// Memory mapper for cleanup on drop.
    mapper: Arc<dyn MemoryMapper>,
    /// Unwind registry for cleanup on drop.
    unwind: Arc<dyn UnwindRegistry>,
}

// MappedImage contains a raw pointer but is single-owner and thread-confined.
// The pointer is always valid between construction and drop.
unsafe impl Send for MappedImage {}

/// A large host page can cover the end of code and the beginning of writable
/// data. In the usual text-then-data layout, move the *whole* image forward
/// so the first writable segment starts a host page. Keep the slide a multiple
/// of 4 KiB for PC-relative page references (in particular ARM64 ADRP).
/// Called only after the region extents and page size have been checked.
fn image_prefix(regions: &[&MapRegion], base: u64, page: u64) -> u64 {
    if page <= 4096 {
        return 0;
    }
    let mut code_end = 0;
    let mut data_start = u64::MAX;
    for region in regions {
        let offset = region.vmaddr - base;
        if region.protection.contains(VmProt::EXECUTE) {
            code_end = code_end.max(offset + region.vmsize);
        }
        if region.protection.contains(VmProt::WRITE) {
            data_start = data_start.min(offset);
        }
    }
    if code_end <= data_start
        && code_end > (data_start & !(page - 1))
        && data_start.is_multiple_of(4096)
    {
        page - (data_start % page)
    } else {
        0
    }
}

impl MappedImage {
    /// The preferred load address (lowest vmaddr among mapped segments).
    ///
    /// Export trie offsets are relative to this address.
    pub fn preferred_base(&self) -> u64 {
        self.segments.iter().map(|s| s.vmaddr).min().unwrap_or(0)
    }

    /// Map all segments from a MappingPlan into the current process.
    ///
    /// Creates a single contiguous anonymous mapping that covers the
    /// entire virtual address range of the binary (excluding __PAGEZERO).
    /// Each segment is placed at its correct relative offset within this
    /// allocation, preserving PC-relative references between segments.
    ///
    /// All memory is initially RW to allow fixup application.
    /// Call `protect()` after fixups to tighten permissions.
    pub fn map(
        plan: &MappingPlan,
        binary_data: &[u8],
        mapper: Arc<dyn MemoryMapper>,
        unwind: Arc<dyn UnwindRegistry>,
    ) -> Result<Self, ExecError> {
        let page_size = mapper.page_size();

        // Collect non-PAGEZERO regions
        let regions: Vec<&MapRegion> = plan
            .regions
            .iter()
            .filter(|r| r.segment_name != "__PAGEZERO" && r.vmsize != 0)
            .collect();

        if regions.is_empty() {
            return Ok(Self {
                segments: Vec::new(),
                slide: 0,
                alloc_base: ptr::null_mut(),
                alloc_size: 0,
                mapper,
                unwind,
            });
        }

        // Check both the source slice and the destination before the first
        // allocation. MappingPlan can also come from an external report.
        let mut span = Span::default();
        for region in &regions {
            span.include(region.extent(), binary_data.len() as u64)
                .map_err(|_| ExecError::SegmentOutOfBounds {
                    segment: region.segment_name.clone(),
                    fileoff: region.fileoff,
                    filesize: region.filesize,
                    binary_len: binary_data.len() as u64,
                })?;
        }
        let invalid = || ExecError::MmapFailed {
            segment: "contiguous_region".into(),
            source: std::io::Error::other("invalid image span or page size"),
        };
        let bounds = span.reservation(page_size as u64).map_err(|_| invalid())?;
        let min_vmaddr = bounds.start;
        let prefix = image_prefix(&regions, min_vmaddr, page_size as u64);
        let size = if prefix == 0 {
            bounds.end - min_vmaddr
        } else {
            let end = span.reservation(1).map_err(|_| invalid())?.end;
            (end - min_vmaddr)
                .checked_add(prefix)
                .and_then(|len| len.checked_next_multiple_of(page_size as u64))
                .ok_or_else(invalid)?
        };
        let alloc_size = usize::try_from(size).map_err(|_| invalid())?;
        if alloc_size > isize::MAX as usize {
            return Err(invalid());
        }

        // Allocate one contiguous image region (memfd-backed on Linux for
        // proper W^X support, anonymous on macOS).
        let alloc_base = mapper
            .map_image_pages(alloc_size)
            .map_err(|e| ExecError::MmapFailed {
                segment: "contiguous_region".to_string(),
                source: std::io::Error::other(e.to_string()),
            })?;
        let slide = (alloc_base as u64)
            .wrapping_add(prefix)
            .wrapping_sub(min_vmaddr)
            .cast_signed();

        // Place each segment at its correct relative offset
        let mut segments = Vec::with_capacity(regions.len());
        for region in &regions {
            let offset_in_alloc = (prefix + (region.vmaddr - min_vmaddr)) as usize;
            // SAFETY: the validated span contains this nonempty segment.
            // The mapper returned a writable allocation of the rounded span.
            let seg_base = unsafe { alloc_base.add(offset_in_alloc) };
            // Do not round an unaligned segment beyond the allocation.
            let end = offset_in_alloc + region.vmsize as usize;
            let seg_size = end.next_multiple_of(page_size) - offset_in_alloc;

            // Copy file-backed data
            if region.filesize > 0 {
                let src = &binary_data
                    [region.fileoff as usize..(region.fileoff + region.filesize) as usize];
                // SAFETY: validate limited the source to binary_data and
                // the copy to vmsize. The new allocation is disjoint.
                unsafe {
                    ptr::copy_nonoverlapping(src.as_ptr(), seg_base, src.len());
                }
            }
            // Remainder is already zero-filled by MAP_ANON

            segments.push(MappedSegment {
                name: region.segment_name.clone(),
                base: seg_base,
                size: seg_size,
                vmaddr: region.vmaddr,
                protection: region.protection,
                fileoff: region.fileoff,
                filesize: region.filesize,
            });
        }

        Ok(Self {
            segments,
            slide,
            alloc_base,
            alloc_size,
            mapper,
            unwind,
        })
    }

    /// Find the mapped segment by name.
    pub fn segment(&self, name: &str) -> Option<&MappedSegment> {
        self.segments.iter().find(|s| s.name == name)
    }

    /// Get a mutable pointer into a segment at the given offset.
    ///
    /// Returns None if the segment is not found or offset is out of bounds.
    pub fn segment_ptr_mut(&self, segment_name: &str, offset: u64) -> Option<*mut u8> {
        let seg = self.segment(segment_name)?;
        if offset >= seg.size as u64 {
            return None;
        }
        Some(unsafe { seg.base.add(offset as usize) })
    }

    /// Match a file-backed segment by address and source range. Keep pointer
    /// provenance tied to the private reservation even when names repeat.
    pub(crate) fn file_backed_base(&self, source: &macho_types::Segment) -> Option<*mut u8> {
        let address = source.vmaddr.wrapping_add_signed(self.slide);
        let start = usize::try_from(address)
            .ok()?
            .checked_sub(self.alloc_base.addr())?;
        let len = usize::try_from(source.filesize).ok()?;
        if start.checked_add(len)? > self.alloc_size {
            return None;
        }
        let base = self.alloc_base.wrapping_add(start);
        self.segments
            .iter()
            .find(|s| {
                s.base == base
                    && s.vmaddr == source.vmaddr
                    && s.name == source.name
                    && s.fileoff == source.fileoff
                    && s.filesize == source.filesize
                    && len <= s.size
            })
            .map(|_| base)
    }

    /// Tighten memory protections to match declared segment permissions.
    ///
    /// Must be called after all fixups have been applied.
    ///
    /// Uses page-aware protection: when the host page size is larger than
    /// the Mach-O segment alignment, multiple segments may share a host
    /// page. Use the union of compatible permissions. Reject a page
    /// requiring both write and execute before guest code can run.
    /// Whole pages between segments are inaccessible after finalization.
    pub fn protect(&self) -> Result<(), ExecError> {
        self.protect_page_aware(false)
    }

    /// Internal page-aware protection implementation.
    fn protect_page_aware(&self, executable_only: bool) -> Result<(), ExecError> {
        let page_size = self.mapper.page_size();
        if !page_size.is_power_of_two() {
            return Err(ExecError::MprotectFailed {
                segment: "contiguous_region".into(),
                source: std::io::Error::other("invalid host page size"),
            });
        }
        let mut ranges = Vec::with_capacity(self.segments.len() + 1);
        if !executable_only && self.alloc_size != 0 {
            // Include the entire reservation in the sweep. Zero adds no
            // permissions to occupied pages and closes unused fixup pages.
            ranges.push(Run {
                start: self.alloc_base as u64,
                end: (self.alloc_base as u64) + self.alloc_size as u64,
                bits: 0,
            });
        }
        for seg in &self.segments {
            if executable_only && !seg.protection.intersects(VmProt::EXECUTE | VmProt::WRITE) {
                continue;
            }
            let start = seg.base as usize;
            let end = start
                .checked_add(seg.size)
                .and_then(|end| end.checked_next_multiple_of(page_size))
                .ok_or_else(|| ExecError::MprotectFailed {
                    segment: seg.name.clone(),
                    source: std::io::Error::other("invalid page range"),
                })?;
            ranges.push(Run {
                start: (start & !(page_size - 1)) as u64,
                end: end as u64,
                bits: seg.protection.bits(),
            });
        }
        for run in protection_runs(&ranges) {
            let start = run.start as usize;
            let end = run.end as usize;
            let rights = VmProt::from_bits_truncate(run.bits);
            if rights.contains(VmProt::EXECUTE | VmProt::WRITE) {
                return Err(ExecError::MprotectFailed {
                    segment: format!("pages {start:#x}..{end:#x}"),
                    source: std::io::Error::new(
                        std::io::ErrorKind::Unsupported,
                        "writable and executable regions share a host page",
                    ),
                });
            }
            if executable_only && !rights.contains(VmProt::EXECUTE) {
                continue;
            }
            let prot = vmprot_to_protection(rights);
            self.mapper
                .protect(start as *mut u8, end - start, prot)
                .map_err(|e| ExecError::MprotectFailed {
                    segment: format!("pages {start:#x}..{end:#x}"),
                    source: std::io::Error::other(e.to_string()),
                })?;
        }
        Ok(())
    }

    /// Make executable segments (like __TEXT) RX so code can run.
    ///
    /// Call this before constructors — they need __TEXT executable but
    /// __DATA_CONST must stay writable for C++ static initializer writes.
    /// After constructors, call `protect()` to finalize __DATA_CONST → R.
    pub fn protect_executable(&self) -> Result<(), ExecError> {
        self.protect_page_aware(true)
    }

    /// Get the base address of __TEXT for computing entry point addresses.
    pub fn text_base(&self) -> Result<*const u8, ExecError> {
        self.segment("__TEXT")
            .map(|s| s.base as *const u8)
            .ok_or(ExecError::NoTextSegment)
    }

    /// Total mapped size (the contiguous allocation size).
    pub fn total_mapped_size(&self) -> usize {
        self.alloc_size
    }
}

impl Drop for MappedImage {
    fn drop(&mut self) {
        // Unregister any unwind sections for this image before unmapping
        if let Some(text_seg) = self
            .segments
            .iter()
            .find(|s| s.name == "__TEXT")
            .or_else(|| self.segments.iter().find(|s| s.name == "__TEXT_EXEC"))
        {
            if let Err(e) = self.unwind.unregister(text_seg.base as usize) {
                log::warn!("MappedImage Drop: failed to unregister unwind info: {}", e);
            }
        }

        if !self.alloc_base.is_null() && self.alloc_size > 0 {
            if let Err(e) = self.mapper.unmap(self.alloc_base, self.alloc_size) {
                log::warn!(
                    "MappedImage Drop: failed to unmap {:#x} ({} bytes): {}",
                    self.alloc_base as usize,
                    self.alloc_size,
                    e
                );
            }
        }
    }
}

/// Convert VmProt flags to platform Protection.
fn vmprot_to_protection(prot: VmProt) -> Protection {
    Protection {
        read: prot.contains(VmProt::READ),
        write: prot.contains(VmProt::WRITE),
        execute: prot.contains(VmProt::EXECUTE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vmprot_to_protection_readonly() {
        let p = vmprot_to_protection(VmProt::READ);
        assert!(p.read);
        assert!(!p.write);
        assert!(!p.execute);
    }

    #[test]
    fn vmprot_to_protection_rx() {
        let p = vmprot_to_protection(VmProt::READ | VmProt::EXECUTE);
        assert!(p.read);
        assert!(!p.write);
        assert!(p.execute);
    }

    #[test]
    fn vmprot_to_protection_rw() {
        let p = vmprot_to_protection(VmProt::READ | VmProt::WRITE);
        assert!(p.read);
        assert!(p.write);
        assert!(!p.execute);
    }

    #[test]
    fn vmprot_to_protection_none() {
        let p = vmprot_to_protection(VmProt::empty());
        assert!(!p.read);
        assert!(!p.write);
        assert!(!p.execute);
    }
}
