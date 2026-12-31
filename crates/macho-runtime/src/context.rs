//! Runtime execution context — mutable state during a run.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use libsystem_shims::{ShimConfig, ShimTable};

use crate::config::ShimSet;

// Shim entries are static. Derive the key from the entire configuration so a
// new switch cannot accidentally share a table with another configuration.
static SHIM_TABLE_CACHE: LazyLock<Mutex<HashMap<ShimSet, ShimTable>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Mutable runtime state created at the start of execution.
pub struct RuntimeContext {
    /// Symbol → address shim table.
    pub shim_table: ShimTable,
}

impl RuntimeContext {
    /// Build the runtime context: create shim table and install shims
    /// according to the configuration.
    pub fn new(shim_config: &ShimConfig, shim_set: &ShimSet) -> Self {
        // Process identity is stored separately from the static table entries.
        {
            let guard = SHIM_TABLE_CACHE
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(cached) = guard.get(shim_set) {
                return Self {
                    shim_table: cached.clone(),
                };
            }
        }

        // Cold path: build the full table, then cache it for subsequent runs.
        // The default table has about 2,450 entries on Linux. Account for
        // the largest groups up front so registration avoids rehashing.
        let capacity = match (shim_set.darwin_stubs, shim_set.foundation) {
            (true, true) => 2500,
            (true, false) => 1700,
            (false, true) => 1200,
            (false, false) => 512,
        };
        let mut table = ShimTable::with_capacity(capacity);

        if shim_set.process {
            libsystem_shims::ProcessShims::install(&mut table, shim_config);
        }
        if shim_set.tls {
            libsystem_shims::TlsShims::install(&mut table);
        }
        if shim_set.dispatch {
            libsystem_shims::DispatchShims::install(&mut table);
        }
        if shim_set.pthread {
            libsystem_shims::PthreadShims::install(&mut table);
        }
        if shim_set.mach {
            libsystem_shims::MachShims::install(&mut table);
        }
        if shim_set.lifecycle {
            libsystem_shims::LifecycleShims::install(&mut table);
        }
        if shim_set.ptrauth {
            libsystem_shims::PtrauthShims::install(&mut table);
        }
        if shim_set.objc {
            objc_runtime::ObjcShims::install(&mut table);
        }
        if shim_set.foundation {
            cf_lite::FoundationShims::install(&mut table);
        }
        if shim_set.random {
            libsystem_shims::RandomShims::install(&mut table);
        }
        if shim_set.darwin_stubs {
            libsystem_shims::install_darwin_stubs(&mut table);
        }
        // DarwinCompatShims provides Linux equivalents for macOS-specific
        // C library symbols (__stderrp, __stdoutp, __error, etc.).
        // Always installed — on macOS this is a no-op internally.
        libsystem_shims::DarwinCompatShims::install(&mut table);

        // Socket shims translate macOS AF_*/sockaddr/SOL_SOCKET constants
        // to Linux equivalents.  Always installed.
        libsystem_shims::SocketShims::install(&mut table);

        // Cross-platform shims: variadic ABI translation, stat struct
        // conversion, POSIX extras, ICU.  Always installed.
        libsystem_shims::cross_platform::install_cross_platform_shims(&mut table);

        // CoreGraphics C API shims: CGContext, CGColorSpace, CGImage, CGPath.
        // Must come after Foundation shims since they share the shim table.
        if shim_set.cg {
            cg_shims::register_cg_shims(&mut table);
        }

        log::info!("RuntimeContext: installed {} shims", table.len());

        // Populate cache; use entry() to avoid overwriting a concurrently-stored entry.
        SHIM_TABLE_CACHE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(shim_set.clone())
            .or_insert_with(|| table.clone());

        Self { shim_table: table }
    }
}
