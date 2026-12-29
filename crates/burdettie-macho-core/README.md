# burdettie-macho-core

Borrowed Mach-O metadata for Rust consumers. The crate performs no I/O and uses no project-authored unsafe code. It uses the low-level Mach-O views in [object](https://github.com/gimli-rs/object) with default features disabled. The public types are independent of object and of the Burdettie OS workspace.

```rust
use burdettie_macho_core::{Error, Image, Universal};

fn inspect(file: &[u8], requested_cpu: u32) -> Result<Option<u32>, Error> {
    let table = Universal::parse(file, file.len() as u64, 64)?;
    let Some(row) = table.select(|row| (row.cpu == requested_cpu).then_some(0))? else {
        return Ok(None);
    };
    let image = Image::parse(row.data(file)?)?;
    let _reservation = image.loader_span(row.size, 4096, 64)?;
    Ok(Some(image.header().subtype))
}
```

## Contracts

- Universal accepts an unaligned table prefix and a separate file length. Supply a consumer-specific row limit. The strict selector validates every row and keeps the first minimum rank. Use candidates for per-row results and custom tie handling. CPU support and emulation policy belong to the consumer.
- Image accepts a thin header plus its complete declared command area. Iterate commands to completion and propagate errors. Segment decoding and symbol traversal are opt-in. Supply the same complete thin slice when visiting symbols. Missing or invalid symbol names produce None.
- File offsets are relative to the selected slice. Treat input bytes as immutable for the lifetime of all views. These are structural checks only. No signing, platform policy, execution admission, mapping, address placement or fixups are performed.
- Test with `cargo test -p burdettie-macho-core --locked` from the workspace. The synthetic tests require no SDK. MIT or Apache-2.0 at your option.

## Loader-facing helpers

`Command::check_loader_record` adds width, alignment, section, thread-payload, path and fixed-command checks for loaders. Use `Image::loader_span(slice_size, alignment, segment_limit)` to check every record and obtain the unslid reservation. Supply the selected slice length even if only the command prefix is buffered. The caller chooses the alignment and maximum number of mapped segments. The check bounds file ranges for all segments, excludes `__PAGEZERO` and zero-VM segments from placement and enforces the 32-bit guest address ceiling. The result is 0..0 for an empty reservation. The report reader can still preserve an opaque command. Architecture-specific thread flavors, CPU policy and dynamic linking belong to the caller.

The `mapping` module computes checked extents, contiguous reservations, zero-fill ranges and protection intervals without allocating or performing system calls. Use `Span` for the unslid image, then call `Extent::layout` with a relocated address and the actual slice offset. The host page size controls mappings. The tail alignment controls guest coverage, with 1 for a byte-precise end. Both must be powers of two. `protection_runs` unions overlapping bits, coalesces adjacent identical runs and skips gaps. Its work scales quadratically with the number of segments and independently of the number of pages. Apply a consumer-specific segment limit to untrusted inputs.

The [private C adapter](../burdettie-macho-ffi) builds separately. It is unnecessary for Rust callers.
