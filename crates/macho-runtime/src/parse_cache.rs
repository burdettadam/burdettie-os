//! The cache holds a thin image and its parse. Its identity covers the full
//! file, including the FAT table and every unselected slice. Read through
//! the current platform on every invocation, even after a runtime reset.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use libsystem_shims::exit_registry::ExitRoute;
use macho_parse::ParsedMachO;
use macho_types::CpuType;
use sha2::{Digest, Sha256};

use crate::config::RuntimeConfig;
use crate::error::RuntimeError;
use crate::platform_adapters::ProviderHasher;

#[derive(Clone)]
pub(crate) struct CachedBinary {
    pub(crate) data: Arc<[u8]>,
    pub(crate) parsed: Arc<ParsedMachO>,
    pub(crate) fixups: Arc<macho_exec::ChainedFixupCache>,
    source_sha256: [u8; 32],
}

type ByPath = HashMap<PathBuf, CachedBinary>;
// A native and an interpreted launch can select different slices of one revision.
static CACHE: LazyLock<Mutex<HashMap<u32, ByPath>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

// Reuse one small allocation per loader thread. Never keep a borrow across
// platform callbacks, retain a large universal binary, or skip a fresh read.
const MAX_READ_CAPACITY: usize = 256 * 1024;
thread_local! {
    static READ_BUFFER: Cell<Vec<u8>> = const { Cell::new(Vec::new()) };
}

fn lookup(cpu: CpuType, path: &Path, digest: &[u8; 32]) -> Option<CachedBinary> {
    CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&u32::from(cpu))?
        .get(path)
        .filter(|image| &image.source_sha256 == digest)
        .cloned()
}

/// The boolean preserves the typestate loader's cache-hit trace.
/// Admission remains a separate step on every launch, including hits.
pub(crate) fn load_main(
    path: &Path,
    config: &RuntimeConfig,
    route: ExitRoute,
) -> Result<(CachedBinary, bool), RuntimeError> {
    macho_parse::set_platform_hasher(Arc::new(ProviderHasher::new(config.platform.clone())));
    let source = config
        .platform
        .fs()
        .read_reusing(path, READ_BUFFER.take())
        .map_err(|source| RuntimeError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    // Keep the original parse-only preference on hosts without a native backend.
    let cpu = crate::exit_lifecycle::route_cpu(route).unwrap_or(CpuType::Arm64);
    let result = lookup_or_parse(path, cpu, &source);
    if source.capacity() <= MAX_READ_CAPACITY {
        let mut empty = source;
        empty.clear();
        READ_BUFFER.set(empty);
    }
    result
}

fn lookup_or_parse(
    path: &Path,
    cpu: CpuType,
    source: &[u8],
) -> Result<(CachedBinary, bool), RuntimeError> {
    let source_sha256 = Sha256::digest(source).into();
    if let Some(hit) = lookup(cpu, path, &source_sha256) {
        return Ok((hit, true));
    }

    // Keep filesystem I/O, hashing and parsing outside the global lock.
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if path != canonical {
        if let Some(hit) = lookup(cpu, &canonical, &source_sha256) {
            CACHE
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .entry(u32::from(cpu))
                .or_default()
                .insert(path.to_path_buf(), hit.clone());
            return Ok((hit, true));
        }
    }

    // The mapper must see the same bytes against which offsets were decoded.
    let (parsed, selected) = macho_parse::parse_auto_with_slice(source, cpu)?;
    let data = Arc::from(selected);
    let parsed = Arc::new(parsed);
    let image = CachedBinary {
        fixups: Arc::new(macho_exec::ChainedFixupCache::new(&parsed, &data)),
        data,
        parsed,
        source_sha256,
    };
    let mut guard = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let cache = guard.entry(u32::from(cpu)).or_default();
    if path != canonical {
        cache.insert(path.to_path_buf(), image.clone());
    }
    cache.insert(canonical, image.clone());
    Ok((image, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

    struct TempDirectory(PathBuf);

    impl TempDirectory {
        fn new() -> Self {
            let id = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("burdettie-parse-cache-{}-{id}", std::process::id()));
            std::fs::create_dir(&path).expect("create isolated cache test directory");
            Self(path)
        }
    }

    impl Drop for TempDirectory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Minimal valid ARM64 MH_EXECUTE with one file-backed __TEXT segment.
    fn image(marker: u8) -> Vec<u8> {
        let mut segment = vec![0_u8; 72];
        segment[0..4].copy_from_slice(&0x19_u32.to_le_bytes()); // LC_SEGMENT_64
        segment[4..8].copy_from_slice(&72_u32.to_le_bytes());
        segment[8..14].copy_from_slice(b"__TEXT");
        segment[24..32].copy_from_slice(&0x1_0000_0000_u64.to_le_bytes());
        segment[32..40].copy_from_slice(&0x4000_u64.to_le_bytes());
        segment[48..56].copy_from_slice(&0x4000_u64.to_le_bytes());
        segment[56..60].copy_from_slice(&7_u32.to_le_bytes());
        segment[60..64].copy_from_slice(&5_u32.to_le_bytes());

        let mut bytes = Vec::with_capacity(0x4000);
        for value in [0xfeed_facf_u32, 0x0100_000c_u32, 0, 2, 1, 72, 0, 0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(&segment);
        bytes.resize(0x4000, 0);
        // Change an otherwise ignored payload byte without changing file size
        // or parsed load-command metadata.
        bytes[0x3fff] = marker;
        bytes
    }

    fn load(path: &Path) -> (CachedBinary, bool) {
        load_main(
            path,
            &RuntimeConfig::permissive(path),
            ExitRoute::Arm64Interpreter,
        )
        .expect("load fixture")
    }

    #[test]
    fn repeated_reads_follow_growth_truncation_and_limit_retained_capacity() {
        let dir = TempDirectory::new();
        let path = dir.0.join("changing-size");
        let small = image(1);
        std::fs::write(&path, &small).unwrap();
        assert!(!load(&path).1);
        let mut large = small.clone();
        large.resize(MAX_READ_CAPACITY + 1, 7);
        std::fs::write(&path, &large).unwrap();
        let (grown, hit) = load(&path);
        assert!(!hit);
        assert_eq!(&*grown.data, &large);
        assert_eq!(READ_BUFFER.take().capacity(), 0);
        std::fs::write(&path, &small).unwrap();
        let (shrunk, hit) = load(&path);
        assert!(!hit);
        assert_eq!(&*shrunk.data, &small);
        std::fs::write(&path, &small[..4]).unwrap();
        assert!(load_main(
            &path,
            &RuntimeConfig::permissive(&path),
            ExitRoute::Arm64Interpreter,
        )
        .is_err());
    }

    #[test]
    fn unchanged_source_reuses_the_parse_but_a_missing_file_still_fails() {
        let dir = TempDirectory::new();
        let path = dir.0.join("app");
        std::fs::write(&path, image(1)).unwrap();
        let (first, hit) = load(&path);
        assert!(!hit);
        let (again, hit) = load(&path);
        assert!(hit);
        assert!(Arc::ptr_eq(&again.data, &first.data));
        assert!(Arc::ptr_eq(&again.fixups, &first.fixups));
        assert!(Arc::ptr_eq(&again.parsed, &first.parsed));
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(
            load_main(
                &path,
                &RuntimeConfig::permissive(&path),
                ExitRoute::Arm64Interpreter
            ),
            Err(RuntimeError::Io { .. })
        ));
    }

    #[test]
    fn same_size_replacement_invalidates_raw_and_canonical_aliases() {
        let dir = TempDirectory::new();
        let sub = dir.0.join("sub");
        std::fs::create_dir(&sub).unwrap();
        let raw = sub.join("../app");
        std::fs::write(&raw, image(1)).unwrap();
        let canonical = raw.canonicalize().unwrap();
        assert_ne!(raw, canonical);
        let (original, _) = load(&canonical);
        let (alias, hit) = load(&raw);
        assert!(hit && Arc::ptr_eq(&original.parsed, &alias.parsed));
        std::fs::write(&canonical, image(2)).unwrap();
        let (replacement, hit) = load(&raw);
        assert!(!hit);
        assert_eq!(replacement.data.as_ref(), image(2));
        let (again, hit) = load(&canonical);
        assert!(hit && Arc::ptr_eq(&replacement.parsed, &again.parsed));
        assert_eq!(original.data.as_ref(), image(1));
    }

    #[test]
    fn malformed_replacement_cannot_reuse_or_poison_an_earlier_parse() {
        let dir = TempDirectory::new();
        let path = dir.0.join("app");
        let mut data = image(3);
        std::fs::write(&path, &data).unwrap();
        let (first, _) = load(&path);
        data[0] = 0;
        std::fs::write(&path, data).unwrap();
        assert!(matches!(
            load_main(
                &path,
                &RuntimeConfig::permissive(&path),
                ExitRoute::Arm64Interpreter
            ),
            Err(RuntimeError::Parse(_))
        ));
        std::fs::write(&path, image(3)).unwrap();
        let (again, hit) = load(&path);
        assert!(hit && Arc::ptr_eq(&first.parsed, &again.parsed));
    }

    #[test]
    fn cache_binds_the_complete_universal_file_and_maps_only_the_selected_slice() {
        let dir = TempDirectory::new();
        let path = dir.0.join("app");
        let mut fat: Vec<_> = [
            0xcafebabe, 2, 0x01000007, 3, 0x4000, 0x4000, 14, 0x0100000c, 0, 0x8000, 0x4000, 14,
        ]
        .into_iter()
        .flat_map(u32::to_be_bytes)
        .collect();
        fat.resize(0x4000, 0);
        let mut intel = image(1);
        intel[4..8].copy_from_slice(&0x01000007_u32.to_le_bytes());
        intel[8..12].copy_from_slice(&3_u32.to_le_bytes());
        fat.extend_from_slice(&intel);
        fat.extend(image(2));
        std::fs::write(&path, &fat).unwrap();
        let (first, hit) = load(&path);
        assert!(!hit);
        assert_eq!(first.parsed.header.cpu_type, CpuType::Arm64);
        assert_eq!(first.data.as_ref(), image(2));
        let native =
            || load_main(&path, &RuntimeConfig::permissive(&path), ExitRoute::Native).unwrap();
        if cfg!(target_arch = "x86_64") {
            let (x86, hit) = native();
            assert!(!hit);
            assert_eq!(x86.parsed.header.cpu_type, CpuType::X86_64);
            assert_eq!(x86.data.as_ref(), intel);
            assert!(!Arc::ptr_eq(&x86.fixups, &first.fixups));
            assert!(native().1);
        } else if cfg!(target_arch = "aarch64") {
            let (arm, hit) = native();
            assert!(hit && Arc::ptr_eq(&arm.parsed, &first.parsed));
        }
        let (again, hit) = load(&path);
        assert!(hit && Arc::ptr_eq(&again.parsed, &first.parsed));

        // Only the unselected slice changes. The complete revision must miss.
        fat[0x7fff] = 9;
        std::fs::write(&path, &fat).unwrap();
        let (updated, hit) = load(&path);
        assert!(!hit);
        assert_eq!(updated.data, first.data);
        assert!(!Arc::ptr_eq(&updated.parsed, &first.parsed));
        assert!(!Arc::ptr_eq(&updated.fixups, &first.fixups));
        if cfg!(target_arch = "x86_64") {
            let (x86, hit) = native();
            assert!(!hit);
            assert_eq!(x86.data[0x3fff], 9);
        }

        fat[0xbfff] = 4;
        std::fs::write(&path, &fat).unwrap();
        let (last, hit) = load(&path);
        assert!(!hit);
        assert_eq!(last.data.as_ref(), image(4));
    }
}
