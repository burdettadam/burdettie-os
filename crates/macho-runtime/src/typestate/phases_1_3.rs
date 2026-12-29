use std::marker::PhantomData;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use libsystem_shims::exit_registry::ExitRoute;
use libsystem_shims::ShimConfig;
use macho_exec::{DataSymbolStore, ImageRegistry, StubResolver};

use crate::config::RuntimeConfig;
use crate::context::RuntimeContext;
use crate::error::RuntimeError;
use crate::parse_cache::load_main;
use crate::platform_adapters::{
    ProviderAllocator, ProviderHostSymbols, ProviderThreading, ProviderUnwindRegistry,
};
use crate::tracer::{EventKind, RuntimeTracer};
use crate::{loader, security};

use super::{Checked, Loader, LoaderInner, Mapped, Parsed};

// ── Phase 1: Parse ──────────────────────────────────────────────────

impl Loader<Parsed> {
    /// Read and parse a Mach-O binary, preferring the native CPU in a universal file.
    ///
    /// Re-read the source on each invocation. A matching full-file digest
    /// allows reuse of the immutable thin image and its parsed metadata.
    pub fn parse(binary_path: &Path, mut config: RuntimeConfig) -> Result<Self, RuntimeError> {
        let tracer = config.tracer.take().unwrap_or_else(RuntimeTracer::disabled);
        let (main, cached) = load_main(binary_path, &config, ExitRoute::Native)?;
        let cache_label = if cached { "cached: " } else { "" };
        tracer.record(
            EventKind::Pipeline,
            format!(
                "parsed {} ({cache_label}{} segments, {} commands)",
                binary_path.display(),
                main.parsed.segments.len(),
                main.parsed.commands.len(),
            ),
        );

        Ok(Loader {
            inner: LoaderInner {
                binary_path: binary_path.to_path_buf(),
                config,
                tracer,
                parsed: main.parsed,
                main_data: main.data,
                security_report: None,
                ctx: None,
                host_symbols: None,
                stub_resolver: None,
                registry: None,
                app_idx: 0,
                initializers_run: 0,
            },
            _phase: PhantomData,
        })
    }
}

// ── Phase 2: Security check ─────────────────────────────────────────

impl Loader<Parsed> {
    /// Evaluate the security policy against the parsed binary.
    pub fn check_security(mut self) -> Result<Loader<Checked>, RuntimeError> {
        self.inner.security_report = security::evaluate_security(
            &self.inner.parsed,
            &self.inner.binary_path,
            &self.inner.config,
        )?;
        self.inner.tracer.record(
            EventKind::Pipeline,
            format!(
                "security: {}",
                if self.inner.security_report.is_some() {
                    "evaluated"
                } else {
                    "skipped"
                },
            ),
        );
        Ok(Loader {
            inner: self.inner,
            _phase: PhantomData,
        })
    }
}

// ── Phase 3: Map images ─────────────────────────────────────────────

impl Loader<Checked> {
    /// Build shim table, load dependencies, and map all images into memory.
    pub fn map_images(mut self) -> Result<Loader<Mapped>, RuntimeError> {
        let inner = &mut self.inner;

        // Build shim table
        let shim_setup_start = Instant::now();
        let shim_config = ShimConfig {
            process_name: inner.config.process_name.clone(),
            executable_path: inner.config.process_path.to_string_lossy().to_string(),
            argc: 1,
            argv: vec![inner.config.process_name.clone()],
            env: inner.config.env_overrides.clone(),
        };
        let ctx = RuntimeContext::new(&shim_config, &inner.config.shim_set);
        let shim_setup_time = shim_setup_start.elapsed();
        inner.tracer.record(
            EventKind::Pipeline,
            format!("shims installed: {}", ctx.shim_table.len()),
        );
        inner
            .tracer
            .record_perf_timing("map_images", "shim_setup_us", shim_setup_time);
        inner.tracer.record_perf_counter(
            "map_images",
            "shims_installed",
            ctx.shim_table.len() as u64,
        );

        // Host symbol resolver
        let host_setup_start = Instant::now();
        let host_symbols: Arc<dyn platform_core::symbols::HostSymbolResolver> =
            Arc::new(ProviderHostSymbols::new(inner.config.platform.clone()));

        objc_runtime::set_host_symbols(host_symbols.clone());

        objc_runtime::set_allocator(Arc::new(ProviderAllocator::new(
            inner.config.platform.clone(),
        )));
        objc_runtime::set_threading(Arc::new(ProviderThreading::new(
            inner.config.platform.clone(),
        )));

        let host_setup_time = host_setup_start.elapsed();
        inner
            .tracer
            .record_perf_timing("map_images", "host_setup_us", host_setup_time);

        let stub_resolver_start = Instant::now();
        let stub_resolver = StubResolver::new(host_symbols.clone());
        // Ensure DataSymbolStore singleton is initialized (one-time cost).
        let _ = DataSymbolStore::global();
        inner.tracer.record_perf_timing(
            "map_images",
            "stub_resolver_setup_us",
            stub_resolver_start.elapsed(),
        );

        // Create ImageRegistry and load all images
        let unwind_registry: Arc<dyn platform_core::unwind::UnwindRegistry> =
            Arc::new(ProviderUnwindRegistry::new(inner.config.platform.clone()));

        let mut registry = ImageRegistry::new(inner.config.platform.memory(), unwind_registry);
        let binary_dir = inner.binary_path.parent().unwrap_or(Path::new("."));

        // Embedding callers must not silently lose configured inserted libraries.
        // Apply the same admission report and loader as native/interpreted routes.
        let mut insert_paths = inner.config.insert_libraries.clone();
        for (key, value) in &inner.config.env_overrides {
            if key == "DYLD_INSERT_LIBRARIES" {
                for path in value.split(':').map(str::trim).filter(|p| !p.is_empty()) {
                    insert_paths.push(std::path::PathBuf::from(path));
                }
            }
        }
        if inner
            .security_report
            .as_ref()
            .is_some_and(|report| report.strip_dyld_env)
        {
            if !insert_paths.is_empty() {
                inner.tracer.record(
                    EventKind::Pipeline,
                    format!(
                        "DYLD_INSERT_LIBRARIES: blocked by hardened runtime ({} libraries)",
                        insert_paths.len()
                    ),
                );
            }
            insert_paths.clear();
        }
        if !insert_paths.is_empty() {
            let count = loader::load_insert_libraries(
                &insert_paths,
                &mut registry,
                binary_dir,
                inner.config.platform.fs(),
                &inner.config,
            )?;
            inner.tracer.record(
                EventKind::Pipeline,
                format!(
                    "DYLD_INSERT_LIBRARIES: loaded {count}/{} libraries",
                    insert_paths.len()
                ),
            );
        }

        let dep_stats = loader::load_dependencies(
            &inner.parsed,
            &mut registry,
            binary_dir,
            inner.config.platform.fs(),
            &inner.config,
        )?;
        dep_stats.record_to(&inner.tracer);

        // Arc clones are O(1) refcount increments — no heap allocation.
        let main_data = inner.main_data.clone();
        let main_parsed = inner.parsed.clone();
        let main_load_start = Instant::now();
        let app_idx = registry.load_preparsed("__main__", main_parsed, main_data)?;
        let main_load_time = main_load_start.elapsed();
        inner
            .tracer
            .record_perf_timing("map_images", "main_image_load_us", main_load_time);
        inner.tracer.record_perf_counter(
            "map_images",
            "mapped_images_total",
            registry.images().len() as u64,
        );

        for loaded in registry.images() {
            inner.tracer.record(
                EventKind::ImageLoad,
                format!(
                    "'{}' mapped at {:#x} ({} segments)",
                    loaded.install_name,
                    loaded
                        .image
                        .segments
                        .first()
                        .map(|s| s.base as u64)
                        .unwrap_or(0),
                    loaded.image.segments.len(),
                ),
            );
        }
        log::info!("Loaded {} images (including main)", registry.images().len());

        inner.ctx = Some(ctx);
        inner.host_symbols = Some(host_symbols);
        inner.stub_resolver = Some(stub_resolver);
        inner.registry = Some(registry);
        inner.app_idx = app_idx;

        Ok(Loader {
            inner: self.inner,
            _phase: PhantomData,
        })
    }
}
