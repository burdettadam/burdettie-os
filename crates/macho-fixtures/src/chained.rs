//! Synthetic data for read-only inspection and mapping tests. No executable code.
pub const BASE: u64 = 0x1_0000_0000;
pub const SLOTS: usize = 192;
pub const CHAINS: usize = SLOTS + 24;

/// One empty segment row, then two chains on the same page. The first chain
/// has a rebase and a bind. The second has a single rebase.
pub fn image() -> Vec<u8> {
    let mut b = Vec::new();
    let words = |b: &mut Vec<u8>, values: &[u32]| {
        b.extend(values.iter().flat_map(|x| x.to_le_bytes()));
    };
    words(&mut b, &[0xfeed_facf, 0x0100_0007, 3, 2, 3, 160, 0, 0]);
    for (name, vmaddr, fileoff, size) in [
        (b"__TEXT", BASE, 0_u64, 192_u64),
        (b"__DATA", BASE + 4096, 192, 24),
    ] {
        words(&mut b, &[0x19, 72]);
        b.extend(name);
        b.extend([0; 10]);
        b.extend(
            [vmaddr, 4096, fileoff, size]
                .into_iter()
                .flat_map(u64::to_le_bytes),
        );
        words(&mut b, &[3, 3, 0, 0]);
    }
    words(&mut b, &[0x8000_0034, 16, CHAINS as u32, 96]);
    assert_eq!(b.len(), SLOTS);
    b.extend(((2_u64 << 51) | 0x1234).to_le_bytes());
    b.extend(((1_u64 << 63) | (3 << 24)).to_le_bytes());
    b.extend(0x1020_u64.to_le_bytes());
    assert_eq!(b.len(), CHAINS);
    words(&mut b, &[0, 28, 72, 88, 1, 3, 0]); // ADDEND64
    words(&mut b, &[2, 0, 12]);
    words(&mut b, &[28, (6 << 16) | 4096, 4096, 0, 0]); // PTR_64_OFFSET
    b.extend(
        [1_u16, 0x8001, 0, 0x8010]
            .into_iter()
            .flat_map(u16::to_le_bytes),
    );
    b.resize(CHAINS + 72, 0);
    b.extend(1_u64.to_le_bytes());
    b.extend((-7_i64).to_le_bytes());
    b.extend(b"_foo\0\0\0\0");
    b
}
