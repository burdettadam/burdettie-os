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
