// Each integration target compiles this module independently.
#![allow(dead_code)]

use std::sync::Arc;

use macho_exec::StubResolver;
use platform_core::memory::MemoryMapper;
use platform_core::unwind::UnwindRegistry;

#[allow(unused_imports)]
pub use macho_fixtures::fixtures_dir;
use macho_types::CpuType;

// Native entry and the ARM64 interpreter can share one universal fixture.
// Select before mapping so offsets are relative to the chosen thin image.
fn host_cpu() -> CpuType {
    match std::env::consts::ARCH {
        "x86_64" => CpuType::X86_64,
        "aarch64" => CpuType::Arm64,
        "x86" => CpuType::X86,
        "arm" => CpuType::Arm,
        arch => panic!("no native fixture CPU for {arch}"),
    }
}

fn read_slice(name: &str, execution_cpu: Option<CpuType>) -> Option<Vec<u8>> {
    let file = macho_fixtures::read_fixture(name)?;
    let data = if macho_parse::is_fat(&file) {
        let cpu = execution_cpu.unwrap_or_else(host_cpu);
        macho_parse::fat_slice_for_cpu(&file, cpu)
            .unwrap_or_else(|err| panic!("{name} needs a {cpu:?} slice: {err}"))
            .to_vec()
    } else {
        file
    };
    if let Some(cpu) = execution_cpu {
        // Check the actual thin header, including when a FAT row selected it.
        let parsed = macho_parse::parse(&data).unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_eq!(
            parsed.header.cpu_type, cpu,
            "{name} has the wrong CPU for execution"
        );
    }
    Some(data)
}

pub fn read_fixture(name: &str) -> Option<Vec<u8>> {
    read_slice(name, None)
}

pub fn native_fixture(name: &str) -> Option<Vec<u8>> {
    read_slice(name, Some(host_cpu()))
}

pub fn interpreter_fixture(name: &str) -> Option<Vec<u8>> {
    read_slice(name, Some(CpuType::Arm64))
}

pub fn default_mapper() -> Arc<dyn MemoryMapper> {
    #[cfg(target_os = "macos")]
    {
        Arc::new(platform_darwin_host::DarwinMemoryMapper)
    }
    #[cfg(target_os = "linux")]
    {
        Arc::new(platform_linux::LinuxMemoryMapper)
    }
}

pub fn default_unwind() -> Arc<dyn UnwindRegistry> {
    Arc::new(platform_core::unwind::NoopUnwindRegistry)
}

pub fn default_stub_resolver() -> StubResolver {
    #[cfg(target_os = "macos")]
    let host: Arc<dyn platform_core::symbols::HostSymbolResolver> =
        Arc::new(platform_darwin_host::DarwinSymbolResolver::new());
    #[cfg(target_os = "linux")]
    let host: Arc<dyn platform_core::symbols::HostSymbolResolver> =
        Arc::new(platform_linux::LinuxSymbolResolver::new());
    StubResolver::new(host)
}
