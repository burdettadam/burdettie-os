//! Composite symbol resolver: shims → data symbols → eager cache → safe-symbol StubResolver.
//!
//! The resolution chain tries each source in order. This is the core
//! mechanism that lets us intercept system library calls with our shims
//! while still letting through the curated safe-list of C stdlib symbols
//! via the always-active StubResolver.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use libsystem_shims::ShimTable;
use macho_exec::{DataSymbolStore, StubResolver, SymbolResolver};
use macho_parse::ParsedMachO;
use platform_core::symbols::HostSymbolResolver;

use crate::platform_adapters::{ProviderAllocator, ProviderHostSymbols, ProviderThreading};
use crate::{RuntimeConfig, RuntimeTracer};

/// Install the same platform bridges before binding in all three pipelines.
pub(crate) fn setup_host(
    config: &RuntimeConfig,
    main: &ParsedMachO,
    tracer: &RuntimeTracer,
) -> StubResolver {
    let start = Instant::now();
    let host: Arc<dyn HostSymbolResolver> =
        Arc::new(ProviderHostSymbols::new(config.platform.clone()));
    objc_runtime::set_host_symbols(host.clone());
    objc_runtime::set_allocator(Arc::new(ProviderAllocator::new(config.platform.clone())));
    objc_runtime::set_threading(Arc::new(ProviderThreading::new(config.platform.clone())));
    tracer.record_perf_timing("map_images", "host_setup_us", start.elapsed());

    let start = Instant::now();
    let resolver = resolver_for_image(host, config, main);
    tracer.record_perf_timing("map_images", "stub_resolver_setup_us", start.elapsed());
    resolver
}

fn resolver_for_image(
    host: Arc<dyn HostSymbolResolver>,
    _config: &RuntimeConfig,
    _main: &ParsedMachO,
) -> StubResolver {
    #[cfg(all(target_os = "linux", feature = "defer-libarchive"))]
    if standalone(_config, _main) {
        return StubResolver::deferred(host);
    }
    StubResolver::new(host)
}

/// Use the existing command metadata only as a scheduling hint. Missing or
/// ambiguous tables and extra images keep eager initialization. Actual
/// imports (including chained binds) always go through the normal resolver.
#[cfg(all(target_os = "linux", feature = "defer-libarchive"))]
fn standalone(config: &RuntimeConfig, main: &ParsedMachO) -> bool {
    use macho_types::load_command::LoadCommandPayload;
    if !main.dylibs.is_empty()
        || !config.insert_libraries.is_empty()
        || config
            .env_overrides
            .iter()
            .any(|(k, _)| k == "DYLD_INSERT_LIBRARIES")
    {
        return false;
    }
    let mut tables = main
        .commands
        .iter()
        .filter_map(|command| match &command.payload {
            LoadCommandPayload::Dysymtab {
                nundefsym,
                nindirectsyms,
                ..
            } => Some((*nundefsym, *nindirectsyms)),
            _ => None,
        });
    tables.next() == Some((0, 0)) && tables.next().is_none()
}

/// Pre-resolved symbol map from shared cache export tries.
///
/// Built once at startup by `SharedCacheLoader::eager_export_map()`.
/// Provides O(1) HashMap lookups that bypass the per-symbol `dlsym`
/// overhead of the StubResolver.
pub struct EagerCacheResolver {
    exports: HashMap<String, u64>,
}

impl EagerCacheResolver {
    /// Create a resolver from a pre-built export map.
    pub fn new(exports: HashMap<String, u64>) -> Self {
        Self { exports }
    }

    /// Create an empty resolver (no-op, all lookups return None).
    pub fn empty() -> Self {
        Self {
            exports: HashMap::new(),
        }
    }

    /// Number of pre-resolved symbols.
    pub fn len(&self) -> usize {
        self.exports.len()
    }

    /// Whether the resolver has any pre-resolved symbols.
    pub fn is_empty(&self) -> bool {
        self.exports.is_empty()
    }
}

impl SymbolResolver for EagerCacheResolver {
    fn resolve(&self, symbol_name: &str) -> Option<u64> {
        self.exports.get(symbol_name).copied()
    }
}

/// Layered resolver: shim table first, then DataSymbolStore, then
/// EagerCacheResolver, then StubResolver.
pub struct CompositeResolver<'a> {
    shim_table: &'a ShimTable,
    data_symbols: &'a DataSymbolStore,
    eager_cache: Option<&'a EagerCacheResolver>,
    stub_resolver: Option<&'a StubResolver>,
}

impl<'a> CompositeResolver<'a> {
    pub fn new(
        shim_table: &'a ShimTable,
        data_symbols: &'a DataSymbolStore,
        stub_resolver: Option<&'a StubResolver>,
    ) -> Self {
        Self {
            shim_table,
            data_symbols,
            eager_cache: None,
            stub_resolver,
        }
    }

    /// Set the eager cache resolver tier.
    pub fn with_eager_cache(mut self, cache: &'a EagerCacheResolver) -> Self {
        self.eager_cache = Some(cache);
        self
    }
}

impl SymbolResolver for CompositeResolver<'_> {
    fn resolve(&self, symbol_name: &str) -> Option<u64> {
        // resolve_stripped already tries the exact name first.
        if let Some(addr) = self.shim_table.resolve_stripped(symbol_name) {
            log::trace!("resolved '{}' via shim table", symbol_name);
            return Some(addr);
        }

        // 2. Try DataSymbolStore for constant data symbols (works on Linux too)
        if let Some(addr) = self.data_symbols.resolve(symbol_name) {
            log::trace!("resolved '{}' via DataSymbolStore", symbol_name);
            return Some(addr);
        }

        // 3. Try EagerCacheResolver for pre-resolved shared cache exports
        if let Some(cache) = self.eager_cache {
            if let Some(addr) = cache.resolve(symbol_name) {
                log::trace!("resolved '{}' via EagerCacheResolver", symbol_name);
                return Some(addr);
            }
        }

        // 4. Try StubResolver for safe C stdlib / system symbols (macOS host dlsym)
        if let Some(stub) = self.stub_resolver {
            if let Some(addr) = stub.resolve(symbol_name) {
                log::trace!("resolved '{}' via StubResolver safe-list", symbol_name);
                return Some(addr);
            }
        }

        log::debug!("unresolved symbol: '{}'", symbol_name);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(all(target_os = "linux", feature = "defer-libarchive"))]
    #[test]
    fn defer_only_for_a_single_standalone_image() {
        let header: Vec<_> = [0xfeedfacfu32, 0x01000007, 3, 2, 1, 80, 0, 0, 0xb, 80]
            .into_iter()
            .chain([0; 18])
            .flat_map(u32::to_le_bytes)
            .collect();
        let mut config = RuntimeConfig::permissive(std::path::Path::new("fixture"));
        let mut image = macho_parse::parse(&header).unwrap();
        assert!(standalone(&config, &image));
        config.insert_libraries.push("extra.dylib".into());
        assert!(!standalone(&config, &image));
        config.insert_libraries.clear();
        config
            .env_overrides
            .push(("DYLD_INSERT_LIBRARIES".into(), "extra.dylib".into()));
        assert!(!standalone(&config, &image));
        config.env_overrides.clear();
        image.dylibs.push(macho_types::dylib::DylibRef {
            name: "dependency".into(),
            compatibility_version: 0,
            current_version: 0,
            timestamp: 0,
        });
        assert!(!standalone(&config, &image));
        image.dylibs.clear();
        for offset in [28, 60] {
            // nundefsym and nindirectsyms in LC_DYSYMTAB
            let mut bytes = header.clone();
            bytes[32 + offset] = 1;
            assert!(!standalone(&config, &macho_parse::parse(&bytes).unwrap()));
        }
        image.commands.push(image.commands[0].clone());
        assert!(!standalone(&config, &image));
        image.commands.clear();
        assert!(!standalone(&config, &image));
    }

    fn test_stub_resolver() -> StubResolver {
        #[cfg(target_os = "macos")]
        let host: std::sync::Arc<dyn platform_core::symbols::HostSymbolResolver> =
            std::sync::Arc::new(platform_darwin_host::DarwinSymbolResolver::new());
        #[cfg(target_os = "linux")]
        let host: std::sync::Arc<dyn platform_core::symbols::HostSymbolResolver> =
            std::sync::Arc::new(platform_linux::LinuxSymbolResolver::new());
        StubResolver::new(host)
    }

    #[test]
    fn shim_table_takes_priority() {
        let mut table = ShimTable::new();
        table.register("_printf", 0x1234, "test shim");

        let stub = test_stub_resolver();
        let data = DataSymbolStore::new();
        let composite = CompositeResolver::new(&table, &data, Some(&stub));

        // Should resolve to our shim address, not the host's printf
        let addr = composite.resolve("_printf").unwrap();
        assert_eq!(addr, 0x1234);
    }

    #[test]
    fn data_symbol_store_tier() {
        let table = ShimTable::new(); // empty
        let stub = test_stub_resolver();
        let data = DataSymbolStore::new();
        let composite = CompositeResolver::new(&table, &data, Some(&stub));

        // XPC type tokens should resolve via DataSymbolStore
        let addr = composite.resolve("__xpc_type_dictionary");
        assert!(
            addr.is_some(),
            "DataSymbolStore should resolve __xpc_type_dictionary"
        );
        assert_ne!(addr.unwrap(), 0, "resolved address must be non-NULL");
    }

    #[test]
    fn falls_through_to_stub_resolver() {
        let table = ShimTable::new(); // empty
        let stub = test_stub_resolver();
        let data = DataSymbolStore::new();
        let composite = CompositeResolver::new(&table, &data, Some(&stub));

        // strlen should resolve via the safe-symbol StubResolver
        assert!(composite.resolve("_strlen").is_some());
    }

    #[test]
    fn eager_cache_resolver_intercepts() {
        let mut exports = HashMap::new();
        exports.insert("_my_cached_symbol".to_string(), 0xCAFE_1234u64);

        let table = ShimTable::new();
        let data = DataSymbolStore::new();
        let cache = EagerCacheResolver::new(exports);
        let composite = CompositeResolver::new(&table, &data, None).with_eager_cache(&cache);

        // Should resolve via the eager cache tier
        let addr = composite.resolve("_my_cached_symbol");
        assert_eq!(addr, Some(0xCAFE_1234));
    }

    #[test]
    fn eager_cache_resolver_empty_resolves_nothing() {
        let cache = EagerCacheResolver::empty();
        assert!(cache.is_empty());
        assert_eq!(cache.resolve("_anything"), None);
    }

    #[test]
    fn shim_table_beats_eager_cache() {
        let mut table = ShimTable::new();
        table.register("_printf", 0x1111, "shim");

        let mut exports = HashMap::new();
        exports.insert("_printf".to_string(), 0x2222u64);

        let data = DataSymbolStore::new();
        let cache = EagerCacheResolver::new(exports);
        let composite = CompositeResolver::new(&table, &data, None).with_eager_cache(&cache);

        // Shim table should win over eager cache
        assert_eq!(composite.resolve("_printf"), Some(0x1111));
    }
}
