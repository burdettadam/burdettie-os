//! Native Linux test, isolated from other users of the process-wide loader.
//! Build the source fixtures as described in the Mach-O qualification notes.
#![cfg(all(target_os = "linux", target_pointer_width = "64"))]

use std::path::PathBuf;

use macho_runtime::{reset_runtime_state_for_reuse, Runtime, RuntimeConfig};
use platform_core::symbols::HostSymbolResolver;
use platform_linux::LinuxSymbolResolver;

#[test]
#[ignore = "requires source-built Mach-O fixtures and Linux libarchive with gzip"]
fn archive_constructor_and_repeated_round_trips() {
    let dir = PathBuf::from(std::env::var_os("MACHO_ARCHIVE_FIXTURES").expect("fixture directory"));
    let host = LinuxSymbolResolver::new();
    let visible = || host.resolve("archive_version_number").is_some();
    let mut expected = visible() || !cfg!(feature = "defer-libarchive");
    for (fixture, exit, initializers) in [
        ("return42", 42, 0),
        ("archive_roundtrip", 0, 1),
        ("return42", 42, 0),
        ("archive_roundtrip", 0, 1),
    ] {
        reset_runtime_state_for_reuse();
        let path = dir.join(fixture);
        let result = Runtime::load_and_run(&path, &RuntimeConfig::permissive(&path)).unwrap();
        assert_eq!(result.exit_code, exit, "{fixture}");
        assert_eq!(result.initializers_run, initializers, "{fixture}");
        assert_eq!(result.images_loaded, 1);
        expected |= fixture == "archive_roundtrip";
        assert_eq!(visible(), expected, "{fixture}");
    }
}
