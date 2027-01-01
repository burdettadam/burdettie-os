//! Native Unix memory mapping shared by the Linux and Darwin host PALs.
//! The caller still owns placement, permission policy and mapping lifetime.

#![cfg(unix)]

use platform_core::memory::MemoryMapper;
use platform_core::{PalError, Protection};
use rustix::mm::{self, MapFlags, MprotectFlags, ProtFlags};
use std::ptr::null_mut;

pub struct UnixMemoryMapper;

impl MemoryMapper for UnixMemoryMapper {
    fn page_size(&self) -> usize {
        rustix::param::page_size()
    }

    fn map_anonymous(&self, size: usize) -> Result<*mut u8, PalError> {
        // SAFETY: null requests a kernel-selected address without replacing
        // any live mapping. Ownership is transferred through MemoryMapper.
        unsafe {
            mm::mmap_anonymous(
                null_mut(),
                size,
                ProtFlags::READ | ProtFlags::WRITE,
                MapFlags::PRIVATE,
            )
        }
        .map(|ptr| ptr.cast())
        .map_err(|err| PalError::Memory(format!("mmap failed for {size} bytes: {err}")))
    }

    #[cfg(target_os = "linux")]
    fn map_image_pages(&self, size: usize) -> Result<*mut u8, PalError> {
        let Some(fd) = image_backing(size)? else {
            return self.map_anonymous(size);
        };
        // SAFETY: the private descriptor is sized above and null requests a
        // fresh mapping. OwnedFd closes on every return path.
        let ptr = unsafe {
            mm::mmap(
                null_mut(),
                size,
                ProtFlags::READ | ProtFlags::WRITE,
                MapFlags::SHARED,
                &fd,
                0,
            )
        }
        .map_err(|err| PalError::Memory(format!("mmap (memfd) failed for {size} bytes: {err}")))?;
        Ok(ptr.cast())
    }

    fn protect(&self, addr: *mut u8, size: usize, prot: Protection) -> Result<(), PalError> {
        let mut flags = MprotectFlags::empty();
        flags.set(MprotectFlags::READ, prot.read);
        flags.set(MprotectFlags::WRITE, prot.write);
        flags.set(MprotectFlags::EXEC, prot.execute);
        // SAFETY: MemoryMapper callers must pass a live, owned mapping range.
        unsafe { mm::mprotect(addr.cast(), size, flags) }
            .map_err(|err| PalError::Memory(format!("mprotect failed: {err}")))
    }

    fn unmap(&self, addr: *mut u8, size: usize) -> Result<(), PalError> {
        // SAFETY: MemoryMapper callers must return their original allocation.
        unsafe { mm::munmap(addr.cast(), size) }
            .map_err(|err| PalError::Memory(format!("munmap failed: {err}")))
    }
}

/// Create a fixed-size backing object before exposing any mapping.
#[cfg(target_os = "linux")]
fn image_backing(size: usize) -> Result<Option<rustix::fd::OwnedFd>, PalError> {
    use rustix::fs::{fcntl_add_seals, ftruncate, memfd_create, MemfdFlags, SealFlags};
    use rustix::io::Errno;

    let fd = match memfd_create(
        "macho-image",
        MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
    ) {
        Ok(fd) => fd,
        // Only an unavailable kernel interface warrants the legacy fallback.
        Err(Errno::NOSYS) => return Ok(None),
        Err(err) => return Err(PalError::Memory(format!("memfd_create failed: {err}"))),
    };
    let length =
        u64::try_from(size).map_err(|_| PalError::Memory("memfd length exceeds u64".into()))?;
    ftruncate(&fd, length)
        .map_err(|err| PalError::Memory(format!("ftruncate (memfd) failed: {err}")))?;
    // Keep the length fixed while allowing the existing writable mapping.
    fcntl_add_seals(&fd, SealFlags::SHRINK | SealFlags::GROW)
        .map_err(|err| PalError::Memory(format!("sealing image backing failed: {err}")))?;
    Ok(Some(fd))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_size_power_of_two() {
        assert!(UnixMemoryMapper.page_size().is_power_of_two());
    }

    fn check_mapping(map: impl FnOnce(usize) -> Result<*mut u8, PalError>) {
        let mapper = UnixMemoryMapper;
        let page = mapper.page_size();
        let ptr = map(page * 2).unwrap();
        assert!(!ptr.is_null());
        assert_eq!(ptr.align_offset(page), 0);
        // SAFETY: the two pages are mapped and initially writable.
        unsafe {
            assert!(std::slice::from_raw_parts(ptr, page * 2)
                .iter()
                .all(|&b| b == 0));
            ptr.write(17);
            ptr.add(page).write(23);
        }
        mapper.protect(ptr, page, Protection::READ_ONLY).unwrap();
        // SAFETY: only the first page has been made read-only.
        let second = unsafe { ptr.add(page) };
        mapper.protect(second, page, Protection::NONE).unwrap();
        #[cfg(target_os = "linux")]
        {
            assert_linux_permissions(ptr, "r--");
            assert_linux_permissions(second, "---");
        }
        assert_eq!(unsafe { ptr.read() }, 17);
        mapper
            .protect(second, page, Protection::READ_WRITE)
            .unwrap();
        assert_eq!(unsafe { second.read() }, 23);
        unsafe { second.write(29) };
        mapper.unmap(ptr, page * 2).unwrap();
    }

    #[cfg(target_os = "linux")]
    fn assert_linux_permissions(ptr: *mut u8, expected: &str) {
        let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
        let address = ptr.addr();
        assert!(maps.lines().any(|line| {
            let mut fields = line.split_whitespace();
            let Some((start, end)) = fields.next().and_then(|s| s.split_once('-')) else {
                return false;
            };
            let (Ok(start), Ok(end)) = (
                usize::from_str_radix(start, 16),
                usize::from_str_radix(end, 16),
            ) else {
                return false;
            };
            start <= address
                && address < end
                && fields.next().is_some_and(|p| p.starts_with(expected))
        }));
    }

    #[test]
    fn anonymous_pages_and_subrange_protection() {
        check_mapping(|n| UnixMemoryMapper.map_anonymous(n));
    }

    #[test]
    fn image_pages_and_subrange_protection() {
        check_mapping(|n| UnixMemoryMapper.map_image_pages(n));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn image_backing_length_is_fixed() {
        use rustix::fs::{fcntl_get_seals, ftruncate, SealFlags};
        let page = UnixMemoryMapper.page_size();
        let Some(fd) = image_backing(page).unwrap() else {
            return; // Legacy kernels without memfd are supported.
        };
        let seals = fcntl_get_seals(&fd).unwrap();
        assert!(seals.contains(SealFlags::SHRINK | SealFlags::GROW));
        assert!(ftruncate(&fd, 0).is_err());
        assert!(ftruncate(&fd, u64::try_from(page * 2).unwrap()).is_err());
    }

    #[test]
    fn zero_length_mapping_returns_error() {
        assert!(UnixMemoryMapper.map_anonymous(0).is_err());
        assert!(UnixMemoryMapper.map_image_pages(0).is_err());
    }
}
