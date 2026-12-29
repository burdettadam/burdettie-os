use burdettie_macho_core::{Error, Image};

fn validate(command: &[u32]) -> Result<(), Error> {
    let mut words = vec![0xfeedface, 7, 3, 2, 1, (4 * command.len()) as u32, 0];
    words.extend_from_slice(command);
    let bytes: Vec<_> = words.into_iter().flat_map(u32::to_le_bytes).collect();
    for record in Image::parse(&bytes)?.commands() {
        record?.check_loader_record()?;
    }
    Ok(())
}

#[test]
fn thread_state_is_bounded_by_its_own_frame() {
    assert_eq!(validate(&[5, 12, 1]), Err(Error::TruncatedThread));
    assert_eq!(validate(&[5, 20, 1, 2, 0]), Err(Error::InvalidThread));
    assert_eq!(validate(&[5, 16, 1, 1, 0]), Err(Error::TruncatedThread));
    // CPU-specific flavor and count policy stay in the consumer.
    assert!(validate(&[5, 20, 99, 1, 0]).is_ok());
}

#[test]
fn loader_rejects_truncated_payloads_but_retains_unknown_commands() {
    for cmd in [0x1b, 0x80000028, 0x32, 0x24] {
        assert_eq!(validate(&[cmd, 8]), Err(Error::TruncatedCommand));
    }
    assert_eq!(validate(&[0x19, 8]), Err(Error::InvalidSegment));
    assert_eq!(validate(&[0xe, 16, 8, 0]), Err(Error::InvalidPath));
    assert_eq!(
        validate(&[0xe, 16, 12, 0x41414141]),
        Err(Error::InvalidPath)
    );
    assert!(validate(&[0xe, 16, 12, 0x78]).is_ok());
    assert!(validate(&[0x70000000, 8]).is_ok());
}

// Encode independently of object so these checks work on either host byte order.
fn image32(regions: &[(&[u8], u32, u32, u32, u32)]) -> Vec<u8> {
    let count = regions.len() as u32;
    let mut bytes: Vec<_> = [0xfeedface, 18, 0, 2, count, count * 56, 0]
        .into_iter()
        .flat_map(u32::to_be_bytes)
        .collect();
    for &(name, address, size, offset, len) in regions {
        bytes.extend([1, 56].into_iter().flat_map(u32::to_be_bytes));
        let end = bytes.len() + 16;
        bytes.extend_from_slice(name);
        bytes.resize(end, 0);
        bytes.extend(
            [address, size, offset, len, 7, 1, 0, 0]
                .into_iter()
                .flat_map(u32::to_be_bytes),
        );
    }
    bytes
}

#[test]
fn span_checks_skipped_segments_and_excludes_them_from_the_budget() {
    let mut bytes = image32(&[
        (b"__PAGEZERO", 0, 4096, 0, 0),
        (b"__DATA", 0x6000, 1, 4095, 1),
        (b"__DWARF", 0x9000, 0, 4094, 2),
        (b"__TEXT", 0x1000, 4096, 0, 4096),
    ]);
    let image = Image::parse(&bytes).unwrap();
    assert_eq!(image.loader_span(4096, 4096, 2), Ok(0x1000..0x7000));
    assert_eq!(image.loader_span(4096, 16384, 2), Ok(0x1000..0x9000));
    assert_eq!(
        image.loader_span(4096, 4096, 1),
        Err(Error::TooManySegments)
    );
    assert_eq!(image.loader_span(4096, 3, 2), Err(Error::InvalidLayout));
    let offset = 28 + 2 * 56 + 32;
    bytes[offset..offset + 4].copy_from_slice(&4095u32.to_be_bytes());
    assert_eq!(
        Image::parse(&bytes).unwrap().loader_span(4096, 4096, 2),
        Err(Error::FileRange)
    );
}

#[test]
fn span_bounds_the_backing_slice_and_32_bit_virtual_addresses_independently() {
    let top = 1u64 << 32;
    for (size, expected) in [(4096, Ok(top - 4096..top)), (4097, Err(Error::Address32))] {
        let bytes = image32(&[(b"__TEXT", 0xfffff000, size, 0, 84)]);
        let image = Image::parse(&bytes).unwrap();
        assert_eq!(image.loader_span(84, 4096, 1), expected);
        assert_eq!(image.loader_span(83, 4096, 1), Err(Error::FileRange));
    }
    let bytes = image32(&[]);
    assert_eq!(
        Image::parse(&bytes).unwrap().loader_span(28, 4096, 0),
        Ok(0..0)
    );
}

#[test]
fn wide_span_rejects_overflow_and_late_command_errors() {
    let mut bytes: Vec<_> = [0xfeedfacf, 0x0100000c, 0, 2, 2, 80, 0, 0, 0x19, 72]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    bytes.resize(56, 0);
    bytes.extend(
        [0x1_0000_0000, 4096, 0, 112]
            .into_iter()
            .flat_map(u64::to_le_bytes),
    );
    bytes.resize(104, 0);
    bytes.extend([0x70000000, 8].into_iter().flat_map(u32::to_le_bytes));
    let span = |data: &[u8]| Image::parse(data)?.loader_span(112, 4096, 1);
    assert_eq!(span(&bytes), Ok(0x1_0000_0000..0x1_0000_1000));
    bytes[104] = 0x1b;
    bytes[107] = 0;
    assert_eq!(span(&bytes), Err(Error::TruncatedCommand));
    bytes[104..108].copy_from_slice(&0x70000000u32.to_le_bytes());
    bytes[56..64].copy_from_slice(&u64::MAX.to_le_bytes());
    assert_eq!(span(&bytes), Err(Error::InvalidLayout));
    bytes[72..80].copy_from_slice(&u64::MAX.to_le_bytes());
    assert_eq!(span(&bytes), Err(Error::FileRange));
}
