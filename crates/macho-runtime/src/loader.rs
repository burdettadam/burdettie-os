//! BFS dependency loading and dylib path resolution.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use macho_exec::{normalize_install_name, ImageRegistry};
use macho_parse::{parse_auto_with_slice, ParsedMachO};
use macho_types::CpuType;
use platform_core::fs::FilesystemProvider;
use runtime_diagnostics::DiagEvent;

use crate::config::RuntimeConfig;

use crate::error::RuntimeError;
use crate::tracer::RuntimeTracer;

/// Aggregate timing + counter stats for BFS dependency loading.
#[derive(Debug, Clone, Default)]
pub struct DependencyLoadStats {
    pub direct_deps_requested: usize,
    pub deps_enqueued: usize,
    pub subdeps_enqueued: usize,
    pub system_libraries_skipped: usize,
    pub already_loaded_skipped: usize,
    pub resolve_misses: usize,
    pub resolved: usize,
    pub read_failures: usize,
    pub parse_failures: usize,
    pub load_failures: usize,
    pub images_loaded: usize,
    pub bytes_read: usize,
    pub resolve_time: Duration,
    pub read_time: Duration,
    pub parse_time: Duration,
    pub registry_load_time: Duration,
}

impl DependencyLoadStats {
    pub fn total_time(&self) -> Duration {
        self.resolve_time + self.read_time + self.parse_time + self.registry_load_time
    }

    pub fn record_to(&self, tracer: &RuntimeTracer) {
        tracer.record_perf_timing("map_images", "deps_resolve_us", self.resolve_time);
        tracer.record_perf_timing("map_images", "deps_read_us", self.read_time);
        tracer.record_perf_timing("map_images", "deps_parse_us", self.parse_time);
        tracer.record_perf_timing(
            "map_images",
            "deps_registry_load_us",
            self.registry_load_time,
        );
        tracer.record_perf_timing("map_images", "deps_total_us", self.total_time());
        tracer.record_perf_counter(
            "map_images",
            "direct_deps_requested",
            self.direct_deps_requested as u64,
        );
        tracer.record_perf_counter("map_images", "deps_enqueued", self.deps_enqueued as u64);
        tracer.record_perf_counter(
            "map_images",
            "subdeps_enqueued",
            self.subdeps_enqueued as u64,
        );
        tracer.record_perf_counter(
            "map_images",
            "system_libraries_skipped",
            self.system_libraries_skipped as u64,
        );
        tracer.record_perf_counter(
            "map_images",
            "already_loaded_skipped",
            self.already_loaded_skipped as u64,
        );
        tracer.record_perf_counter("map_images", "resolve_misses", self.resolve_misses as u64);
        tracer.record_perf_counter("map_images", "resolved", self.resolved as u64);
        tracer.record_perf_counter("map_images", "read_failures", self.read_failures as u64);
        tracer.record_perf_counter("map_images", "parse_failures", self.parse_failures as u64);
        tracer.record_perf_counter("map_images", "load_failures", self.load_failures as u64);
        tracer.record_perf_counter("map_images", "images_loaded", self.images_loaded as u64);
        tracer.record_perf_counter("map_images", "bytes_read", self.bytes_read as u64);
    }
}

/// BFS-load the main image's dylib dependencies, skipping system libraries.
pub(crate) fn load_dependencies(
    main_parsed: &ParsedMachO,
    registry: &mut ImageRegistry,
    binary_dir: &Path,
    fs: &dyn FilesystemProvider,
    config: &RuntimeConfig,
) -> Result<DependencyLoadStats, RuntimeError> {
    load_dependencies_from_root(main_parsed, registry, binary_dir, binary_dir, fs, config)
}

/// Use the same traversal and admission path for main and inserted roots.
/// `binary_dir` always belongs to the actual executable; `root_dir` belongs
/// to the image whose load commands seed this traversal.
fn load_dependencies_from_root(
    root_parsed: &ParsedMachO,
    registry: &mut ImageRegistry,
    binary_dir: &Path,
    root_dir: &Path,
    fs: &dyn FilesystemProvider,
    config: &RuntimeConfig,
) -> Result<DependencyLoadStats, RuntimeError> {
    let mut queue: VecDeque<(String, Vec<String>, PathBuf)> = VecDeque::new();
    let mut expanded_images: HashSet<(PathBuf, [u8; 32])> = HashSet::new();
    let mut stats = DependencyLoadStats::default();

    // Seed with this root's direct dependencies and its own loader directory.
    let rpaths = root_parsed.rpaths.clone();
    for dlib in &root_parsed.dylibs {
        if is_system_library(&dlib.name) {
            stats.system_libraries_skipped += 1;
            continue;
        }
        stats.direct_deps_requested += 1;
        stats.deps_enqueued += 1;
        queue.push_back((dlib.name.clone(), rpaths.clone(), root_dir.to_path_buf()));
    }

    while let Some((raw_name, rpaths, loader_dir)) = queue.pop_front() {
        let install_name = normalize_install_name(&raw_name);

        runtime_diagnostics::emit(DiagEvent::ResourceRequest {
            kind: "dylib".into(),
            name: install_name.clone(),
        });

        let resolve_start = Instant::now();
        // Registry-key normalization is not filesystem resolution. In particular,
        // @loader_path/../ must retain its parent traversal until after expansion.
        let resolved_path = resolve_dylib_path(&raw_name, &rpaths, binary_dir, &loader_dir, fs);
        stats.resolve_time += resolve_start.elapsed();

        let Some(path) = resolved_path else {
            log::debug!("Dependency not found locally: {install_name}");
            stats.resolve_misses += 1;
            runtime_diagnostics::emit(DiagEvent::ResourceFailed {
                kind: "dylib".into(),
                name: install_name.clone(),
                reason: "not found on disk".into(),
            });
            continue;
        };
        stats.resolved += 1;

        let read_start = Instant::now();
        let dylib_data = match fs.read(&path) {
            Ok(d) => d,
            Err(e) => {
                stats.read_time += read_start.elapsed();
                stats.read_failures += 1;
                log::warn!("Failed to read {}: {e}", path.display());
                runtime_diagnostics::emit(DiagEvent::ResourceFailed {
                    kind: "dylib".into(),
                    name: install_name.clone(),
                    reason: format!("read error: {e}"),
                });
                continue;
            }
        };
        stats.read_time += read_start.elapsed();
        stats.bytes_read += dylib_data.len();

        // Parse to discover sub-dependencies before loading
        let parse_start = Instant::now();
        // Match the guest image, which may be running under interpretation.
        // All segment and fixup offsets are relative to the selected slice.
        let (sub_parsed, selected) =
            match parse_auto_with_slice(&dylib_data, root_parsed.header.cpu_type) {
                Ok(p) => p,
                Err(e) => {
                    stats.parse_time += parse_start.elapsed();
                    stats.parse_failures += 1;
                    log::warn!("Failed to parse {install_name}: {e}");
                    runtime_diagnostics::emit(DiagEvent::ResourceFailed {
                        kind: "dylib".into(),
                        name: install_name.clone(),
                        reason: format!("parse error: {e}"),
                    });
                    continue;
                }
            };
        stats.parse_time += parse_start.elapsed();

        // Every locally loaded image must pass the same admission evaluator as
        // the main executable before its children are considered or it is mapped.
        crate::security::evaluate_security(&sub_parsed, &path, config)?;

        // A normalized install name is an alias, not an identity. Resolve and
        // inspect the actual file before reusing an existing registry entry.
        let already_loaded = if let Some(existing) = registry.get(&install_name) {
            if existing.data.as_ref() != selected {
                return Err(RuntimeError::SecurityDenied {
                    reasons: vec![format!(
                        "install-name collision for {install_name}: {} resolves to different bytes than the already mapped image",
                        path.display()
                    )],
                });
            }
            stats.already_loaded_skipped += 1;
            true
        } else {
            false
        };

        // Expand each resolved file identity once, not each install-name alias.
        // This preserves @loader_path semantics when two directories contain
        // images with the same relative install name.
        let canonical_path = path.canonicalize().unwrap_or_else(|_| path.clone());
        let content_digest: [u8; 32] = Sha256::digest(&dylib_data).into();
        let expansion_key = (canonical_path, content_digest);
        if expanded_images.insert(expansion_key) {
            let sub_rpaths = sub_parsed.rpaths.clone();
            let sub_loader_dir = path.parent().unwrap_or(binary_dir).to_path_buf();
            for sub_dlib in &sub_parsed.dylibs {
                if is_system_library(&sub_dlib.name) {
                    stats.system_libraries_skipped += 1;
                    continue;
                }
                stats.subdeps_enqueued += 1;
                stats.deps_enqueued += 1;
                queue.push_back((
                    sub_dlib.name.clone(),
                    sub_rpaths.clone(),
                    sub_loader_dir.clone(),
                ));
            }
        }

        if already_loaded {
            continue;
        }

        let load_start = Instant::now();
        match registry.load_preparsed(&install_name, Arc::new(sub_parsed), Arc::from(selected)) {
            Ok(_) => {
                stats.registry_load_time += load_start.elapsed();
                stats.images_loaded += 1;
                log::info!("Loaded dependency: {install_name} ({})", path.display());
                runtime_diagnostics::emit(DiagEvent::ResourceResolved {
                    kind: "dylib".into(),
                    name: install_name,
                    addr: 0, // no single address for an image
                });
            }
            Err(e) => {
                stats.registry_load_time += load_start.elapsed();
                stats.load_failures += 1;
                log::warn!("Failed to load {install_name}: {e}");
                runtime_diagnostics::emit(DiagEvent::ResourceFailed {
                    kind: "dylib".into(),
                    name: install_name,
                    reason: format!("load error: {e}"),
                });
            }
        }
    }

    Ok(stats)
}

/// Check if a dylib name refers to a system library that should be
/// resolved via the host process (StubResolver) rather than loaded
/// from disk.
pub(crate) fn is_system_library(name: &str) -> bool {
    name.starts_with("/usr/lib/") || name.starts_with("/System/") || name.starts_with("/Library/")
}

/// Resolve a dylib install name to a local file path.
///
/// Handles `@rpath/`, `@executable_path/`, `@loader_path/` prefixes
/// by searching relative to the binary directory.
pub(crate) fn resolve_dylib_path(
    name: &str,
    rpaths: &[String],
    binary_dir: &Path,
    loader_dir: &Path,
    fs: &dyn FilesystemProvider,
) -> Option<PathBuf> {
    if let Some(rest) = name.strip_prefix("@rpath/") {
        for rpath in rpaths {
            let resolved = if rpath == "@executable_path" {
                binary_dir.to_path_buf()
            } else if rpath == "@loader_path" {
                loader_dir.to_path_buf()
            } else if let Some(r) = rpath.strip_prefix("@executable_path/") {
                binary_dir.join(r)
            } else if let Some(r) = rpath.strip_prefix("@loader_path/") {
                loader_dir.join(r)
            } else {
                PathBuf::from(rpath)
            };
            let candidate = resolved.join(rest);
            if fs.exists(&candidate) {
                return Some(candidate);
            }
        }
        // Also try binary_dir directly as fallback
        let candidate = binary_dir.join(rest);
        if fs.exists(&candidate) {
            return Some(candidate);
        }
    } else if let Some(rest) = name.strip_prefix("@executable_path/") {
        let candidate = binary_dir.join(rest);
        if fs.exists(&candidate) {
            return Some(candidate);
        }
    } else if let Some(rest) = name.strip_prefix("@loader_path/") {
        let candidate = loader_dir.join(rest);
        if fs.exists(&candidate) {
            return Some(candidate);
        }
    } else {
        let path = PathBuf::from(name);
        if fs.exists(&path) {
            return Some(path);
        }
    }
    None
}

/// Load inserted libraries and traverse each successfully mapped root's
/// dependencies through the same admission path as the main executable.
/// All inserted roots are mapped first, preserving their symbol precedence.
/// `binary_dir` is supplied by the caller, not inferred from process metadata.
///
/// Returns the number of inserted roots loaded, excluding their dependencies.
/// Missing/malformed images, system providers, and install-name alias identity
/// still follow the legacy loader behavior; this is not a complete trust boundary.
pub(crate) fn load_insert_libraries(
    cpu: CpuType,
    paths: &[std::path::PathBuf],
    registry: &mut ImageRegistry,
    binary_dir: &Path,
    fs: &dyn FilesystemProvider,
    config: &RuntimeConfig,
) -> Result<usize, RuntimeError> {
    let mut loaded = 0;
    let mut roots = Vec::new();
    for path in paths {
        let install_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("insert_lib")
            .to_string();
        let data = match fs.read(path) {
            Ok(d) => d,
            Err(e) => {
                log::warn!("DYLD_INSERT_LIBRARIES: cannot read {}: {e}", path.display());
                continue;
            }
        };
        let (parsed, selected) = match parse_auto_with_slice(&data, cpu) {
            Ok(p) => p,
            Err(e) => {
                log::warn!(
                    "DYLD_INSERT_LIBRARIES: cannot parse {}: {e}",
                    path.display()
                );
                continue;
            }
        };
        // Inserted libraries are executable inputs too; reject them before mapping.
        crate::security::evaluate_security(&parsed, path, config)?;
        let parsed = Arc::new(parsed);
        if let Some(existing) = registry.get(&install_name) {
            if existing.data.as_ref() != selected {
                return Err(RuntimeError::SecurityDenied {
                    reasons: vec![format!(
                        "insert-library install-name collision for {install_name}: {} resolves to different bytes than the already mapped image",
                        path.display()
                    )],
                });
            }
            log::debug!("insert library alias already mapped with identical bytes: {install_name}");
            let loader_dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
            roots.push((parsed, loader_dir));
            continue;
        }
        match registry.load_preparsed(&install_name, parsed.clone(), Arc::from(selected)) {
            Ok(_) => {
                log::info!("DYLD_INSERT_LIBRARIES: loaded {}", path.display());
                loaded += 1;
                let loader_dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
                roots.push((parsed, loader_dir));
            }
            Err(e) => {
                log::warn!("DYLD_INSERT_LIBRARIES: cannot load {}: {e}", path.display());
            }
        }
    }

    // Admission of an inserted root is not admission of its dependency closure.
    // Reuse the retained parse result, rather than rereading that root by path.
    // All callers propagate a dependency denial before fixups/guest initialization.
    for (parsed, loader_dir) in roots {
        load_dependencies_from_root(&parsed, registry, binary_dir, &loader_dir, fs, config)?;
    }
    Ok(loaded)
}
