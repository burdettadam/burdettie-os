/* SPDX-License-Identifier: MIT OR Apache-2.0
 * Private host ABI. All pointers are borrowed for one call. Inputs must
 * remain readable and immutable. Outputs must be aligned, writable and
 * disjoint from inputs and one another. No object crosses an allocator.
 * The v1 suffix fixes the record layout. Sizes are in bytes unless a
 * parameter is a count of records. On failure discard all output.
 */
#ifndef BURDETTIE_MACHO_H
#define BURDETTIE_MACHO_H
#include <stddef.h>
#include <stdint.h>

enum {
    BM_OK = 0, BM_NOT_FAT = 1, BM_INVALID = 2, BM_CAPACITY = 3,
    BM_MALFORMED = 4, BM_SHORT = 5, BM_BAD_PATH = 6, BM_ADDRESS_32 = 7,
    BM_FILE_RANGE = 8, BM_SHORT_THREAD = 9, BM_BAD_THREAD = 10
};
enum { BM_MAX_ARCHES = 64, BM_MAX_SEGMENTS = 64 };

struct bm_arch_v1 {
    uint64_t offset, size;
    uint32_t cpu, subtype, index, align;
};
struct bm_table_v1 {
    struct bm_arch_v1 rows[BM_MAX_ARCHES];
    uint32_t count, reserved;
};
struct bm_image_v1 {
    uint64_t base, span;
    uint32_t cpu, subtype, width, big_endian;
};
struct bm_request_v1 {
    uint64_t address, size, offset, file_size;
    uint64_t slice_size, slice_offset, host_page, tail_alignment;
};
struct bm_layout_v1 {
    uint64_t end, page_start, page_end, file_offset;
    uint64_t zero_start, zero_end, anonymous_start;
    uint32_t copy, reserved;
};
struct bm_run_v1 {
    uint64_t start, end;
    uint32_t bits, reserved;
};

#ifdef __cplusplus
extern "C" {
#endif

/* Four bytes required. Returns 1 for a recognized magic and 0 otherwise. */
int32_t bm_is_fat_v1(const uint8_t magic[4]);
/* Return valid candidates in source order. Bad individual rows are skipped.
 * Only rows[0..count] is initialized, with count as the exclusive bound. */
int32_t bm_candidates_v1(const uint8_t *prefix, size_t length, uint64_t file_size,
    struct bm_table_v1 *out, size_t out_size);
/* Metadata must be a stable copy of the thin header and declared commands.
 * Offsets are relative to the start of the command area. */
int32_t bm_inspect_v1(const uint8_t *metadata, size_t length, uint64_t slice_size,
    uint64_t alignment, uint32_t *offsets, size_t capacity,
    struct bm_image_v1 *out, size_t out_size);
int32_t bm_layout_v1(const struct bm_request_v1 *request, size_t request_size,
    struct bm_layout_v1 *out, size_t out_size);
/* At most twice the input record count is required for the output runs. */
int32_t bm_protections_v1(const struct bm_run_v1 *ranges, size_t count,
    struct bm_run_v1 *out, size_t capacity, size_t *written);

#ifdef __cplusplus
}
#endif
#endif
