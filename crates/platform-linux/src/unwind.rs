//! Linux unwind registration via `__register_frame` / `__deregister_frame`.
//!
//! On macOS, `__unw_add_find_dynamic_unwind_sections` provides a callback-based
//! API that the system unwinder invokes lazily.  Linux (libgcc / LLVM libunwind)
//! instead requires explicit `.eh_frame` registration.
//!
//! If a mapped Mach-O only contains `__unwind_info` (compact unwind) and no
//! `__eh_frame`, we convert it on the fly via [`macho_exec::compact_to_ehframe`].

use gimli::{BaseAddresses, CieOrFde, EhFrame, NativeEndian, UnwindSection};
use platform_core::unwind::UnwindRegistry;
use platform_core::PalError;
use std::collections::HashMap;
use std::sync::Mutex;

/// Stable, owned storage. Deregister the same address before freeing it, even
/// when an image is replaced or the registry itself is dropped.
struct RegisteredImage(Vec<u8>);

impl Drop for RegisteredImage {
    fn drop(&mut self) {
        deregister_frame(self.0.as_ptr());
    }
}

/// Mach-O gives us a byte count. Linux __register_frame takes only a pointer
/// and walks records until a zero length. A CIE describes the encoding, but
/// only FDEs describe code. In particular, LLD may leave a lone CIE alongside
/// compact unwind information.
fn prepare_frames(mut bytes: Vec<u8>) -> Result<Option<Vec<u8>>, PalError> {
    let section = EhFrame::new(&bytes, NativeEndian);
    let bases = BaseAddresses::default().set_eh_frame(bytes.as_ptr() as u64);
    let mut entries = section.entries(&bases);
    let mut has_fde = false;
    let invalid = |e| PalError::Other(format!("invalid __eh_frame: {e}"));
    while let Some(entry) = entries.next().map_err(invalid)? {
        let offset = match entry {
            CieOrFde::Cie(cie) => cie.offset(),
            CieOrFde::Fde(partial) => {
                let fde = partial.parse(EhFrame::cie_from_offset).map_err(invalid)?;
                has_fde = true;
                fde.offset()
            }
        };
        // libgcc's registration interface expects 32-bit record lengths.
        if bytes[offset..].starts_with(&u32::MAX.to_ne_bytes()) {
            return Err(PalError::Other("unsupported DWARF64 frame length".into()));
        }
    }
    if !has_fde {
        return Ok(None);
    }
    // Zero padding at the end of an FDE is not a separate length field.
    bytes.extend_from_slice(&0_u32.to_ne_bytes());
    Ok(Some(bytes))
}

/// Unwind registry for Linux using `__register_frame` / `__deregister_frame`.
pub struct LinuxUnwindRegistry {
    /// Map from `text_start` → registered image data.
    images: Mutex<HashMap<usize, RegisteredImage>>,
}

impl LinuxUnwindRegistry {
    pub fn new() -> Self {
        Self {
            images: Mutex::new(HashMap::new()),
        }
    }
}

impl Default for LinuxUnwindRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl UnwindRegistry for LinuxUnwindRegistry {
    fn register(
        &self,
        text_start: usize,
        _text_end: usize,
        compact_unwind: Option<(usize, usize)>,
        eh_frame: Option<(usize, usize)>,
    ) -> Result<(), PalError> {
        // Prefer native __eh_frame if available; otherwise convert from compact.
        let buf: Vec<u8> = if let Some((addr, len)) = eh_frame {
            // Copy the existing .eh_frame bytes so we own them.
            let slice = unsafe { std::slice::from_raw_parts(addr as *const u8, len) };
            slice.to_vec()
        } else if let Some((addr, len)) = compact_unwind {
            // Convert compact unwind → .eh_frame.
            let cu_slice = unsafe { std::slice::from_raw_parts(addr as *const u8, len) };
            let entries = macho_exec::compact_to_ehframe::parse_compact_unwind(cu_slice);
            if entries.is_empty() {
                return Ok(());
            }
            macho_exec::compact_to_ehframe::generate_eh_frame(&entries, text_start)
        } else {
            return Ok(());
        };

        let Some(buf) = prepare_frames(buf)? else {
            return Ok(());
        };

        let mut guard = self
            .images
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.remove(&text_start);
        let ptr = buf.as_ptr();
        register_frame(ptr);
        let image = RegisteredImage(buf);

        log::debug!(
            "LinuxUnwindRegistry: registered eh_frame at {:p} ({} bytes) for text {:#x}",
            ptr,
            image.0.len(),
            text_start,
        );
        guard.insert(text_start, image);
        Ok(())
    }

    fn unregister(&self, text_start: usize) -> Result<(), PalError> {
        let mut guard = self
            .images
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.remove(&text_start).is_some() {
            log::debug!(
                "LinuxUnwindRegistry: deregistered eh_frame for text {:#x}",
                text_start,
            );
        }
        Ok(())
    }
}

// ── Platform-gated FFI ─────────────────────────────────────────────

#[cfg(target_os = "linux")]
fn register_frame(eh_frame: *const u8) {
    extern "C" {
        fn __register_frame(begin: *const u8);
    }
    unsafe {
        __register_frame(eh_frame);
    }
}

#[cfg(target_os = "linux")]
fn deregister_frame(eh_frame: *const u8) {
    extern "C" {
        fn __deregister_frame(begin: *const u8);
    }
    unsafe {
        __deregister_frame(eh_frame);
    }
}

// On non-Linux (e.g. when compiling on macOS for development), no-op.
#[cfg(not(target_os = "linux"))]
fn register_frame(_eh_frame: *const u8) {}

#[cfg(not(target_os = "linux"))]
fn deregister_frame(_eh_frame: *const u8) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_endian = "little")]
    fn cie_only_has_no_code_to_register() {
        // A standalone x86-64 zR CIE, as emitted by LLD for return42.
        let bytes = vec![
            20, 0, 0, 0, 0, 0, 0, 0, 1, b'z', b'R', 0, 1, 0x78, 16, 1, 0x10, 12, 7, 8, 0x90, 1, 0,
            0,
        ];
        assert!(prepare_frames(bytes).unwrap().is_none());
    }

    #[test]
    fn frame_records_need_a_separate_terminator() {
        use macho_exec::compact_to_ehframe::{generate_eh_frame, CompactEntry};
        let entry = CompactEntry {
            func_offset: 64,
            func_length: 16,
            encoding: 0x0400_0000,
            personality_slot_offset: None,
            lsda_offset: None,
        };
        let frames = generate_eh_frame(&[entry], 0x10000);
        let unterminated = &frames[..frames.len() - 4];
        assert_eq!(
            prepare_frames(unterminated.to_vec()).unwrap().unwrap(),
            frames
        );
        assert!(prepare_frames(unterminated[..unterminated.len() - 1].to_vec()).is_err());
        assert!(prepare_frames(frames).unwrap().is_some());
    }
}
