//! Offsets in Mach-O load commands are relative to the selected thin slice.
use std::process::Command;

fn report(image: &[u8]) -> serde_json::Value {
    let path = std::env::temp_dir().join(format!("macho-inspect-{}.bin", std::process::id()));
    let mut file = std::fs::File::create_new(&path).unwrap();
    std::io::Write::write_all(&mut file, image).unwrap();
    drop(file);
    let output = Command::new(env!("CARGO_BIN_EXE_macho-inspect"))
        .args(["--json-full", "--cpu", "arm64"])
        .arg(&path)
        .output();
    std::fs::remove_file(&path).unwrap();
    let output = output.unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn exports_and_full_report_match_the_thin_image() {
    const ARM64: u32 = 0x0100_000c;
    // LC_DYLD_EXPORTS_TRIE at file offset 48. One edge "_x" leads to address 42.
    let mut thin: Vec<_> = [
        0xfeed_facf,
        ARM64,
        0,
        2,
        1,
        16,
        0,
        0,
        0x8000_0033,
        16,
        48,
        10,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    thin.extend([0, 1, b'_', b'x', 0, 6, 2, 0, 42, 0]);
    let mut fat: Vec<_> = [
        0xcafe_babe,
        1,
        ARM64,
        0,
        4096,
        u32::try_from(thin.len()).unwrap(),
        12,
    ]
    .into_iter()
    .flat_map(u32::to_be_bytes)
    .collect();
    fat.resize(4096, 0);
    fat.extend_from_slice(&thin);

    let expected = report(&thin);
    assert_eq!(expected["exports"][0]["name"], "_x");
    assert_eq!(expected["exports"][0]["address"], 42);
    assert_eq!(report(&fat), expected);
}
