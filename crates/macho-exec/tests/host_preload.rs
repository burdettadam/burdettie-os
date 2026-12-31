//! Separate executable so a fake host cannot consume a different test's
//! process-wide library preload.
#![cfg(all(target_os = "linux", feature = "defer-libarchive"))]

use std::sync::{Arc, Mutex};

use macho_exec::StubResolver;
use platform_core::symbols::HostSymbolResolver;

#[derive(Default)]
struct Host {
    calls: Mutex<Vec<String>>,
}

impl HostSymbolResolver for Host {
    fn open_library(&self, path: &str) -> Option<*mut ()> {
        self.calls.lock().unwrap().push(path.to_owned());
        // A missing optional library should not prevent the rest opening.
        (path != "libarchive.so.13").then_some(std::ptr::dangling_mut())
    }

    fn default_handle(&self) -> *mut () {
        self.calls.lock().unwrap().push("default".into());
        std::ptr::null_mut()
    }

    fn resolve(&self, name: &str) -> Option<*const ()> {
        self.calls.lock().unwrap().push(name.to_owned());
        (name == "acl_init").then_some(std::ptr::dangling())
    }

    fn resolve_in(&self, handle: *mut (), name: &str) -> Option<*const ()> {
        assert!(handle.is_null());
        self.resolve(name)
    }
}

#[test]
fn late_host_lookup_preserves_order_and_handles_a_missing_archive() {
    let host = Arc::new(Host::default());
    let resolver = StubResolver::deferred(host.clone());
    assert_eq!(resolver.resolve("_setuid"), None);
    assert!(host.calls.lock().unwrap().is_empty());

    // Concurrent first use of a dependency without an archive_* prefix.
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| assert!(resolver.resolve("_acl_init").is_some()));
        }
    });
    assert_eq!(resolver.resolve("_archive_read_new$UNIX2003"), None);
    let calls = host.calls.lock().unwrap();
    let (opens, lookups) = calls.split_at(calls.iter().position(|s| s == "default").unwrap());
    assert_eq!(
        &opens[..4],
        [
            "libbz2.so.1.0",
            "liblzma.so.5",
            "libz.so.1",
            "libarchive.so.13"
        ]
    );
    assert_eq!(opens.iter().filter(|s| *s == "libarchive.so.13").count(), 1);
    assert!(opens[4..].iter().any(|s| s == "libacl.so.1"));
    assert_eq!(lookups.len(), 10);
    assert!(lookups[1..9].iter().all(|s| s == "acl_init"));
    assert_eq!(lookups[9], "archive_read_new");
}
