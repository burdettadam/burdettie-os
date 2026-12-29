/* SPDX-License-Identifier: MIT OR Apache-2.0 */
/* Synthetic wire records only. No SDK headers or guest libraries required. */
#include "burdettie_macho.h"
/* Some release toolchains define NDEBUG implicitly. All calls below
 * must execute even when the archive and harness are optimized. */
#undef NDEBUG
#include <assert.h>
#include <string.h>
#ifdef __ANDROID__
#include <sys/auxv.h>
#include <unistd.h>
#endif

_Static_assert(sizeof(struct bm_table_v1) == 2056, "table size");
_Static_assert(offsetof(struct bm_arch_v1, index) == 24, "row layout");
_Static_assert(offsetof(struct bm_image_v1, cpu) == 16, "image layout");
_Static_assert(offsetof(struct bm_layout_v1, copy) == 56, "layout flag");
_Static_assert(sizeof(struct bm_run_v1) == 24, "run size");

static void candidates(void) {
    /* Big-endian FAT64. The first row is empty, the second starts above 4 GiB. */
    uint8_t storage[73] = {0};
    uint8_t *p = storage + 1;
    memcpy(p, "\xca\xfe\xba\xbf", 4);
    p[7] = 2;
    p[40] = 1;
    p[43] = 12;
    p[47] = 2;
    p[51] = 1;
    p[62] = 1;
    p[67] = 12;
    struct bm_table_v1 t;
    t.rows[1].index = 123;
    const uint64_t size = (UINT64_C(1) << 32) + 256;
    assert(bm_is_fat_v1(p) && !bm_is_fat_v1(NULL));
    assert(bm_candidates_v1(p, 71, size, &t, sizeof t) == BM_INVALID);
    assert(bm_candidates_v1(p, 72, size, &t, sizeof t - 1) == BM_INVALID);
    assert(bm_candidates_v1(p, 72, size, &t, sizeof t) == BM_OK);
    assert(t.count == 1 && t.rows[0].index == 1 && t.rows[0].align == 12);
    assert(t.rows[1].index == 123);
    assert(t.rows[0].cpu == 0x0100000c && t.rows[0].subtype == 2);
    assert(t.rows[0].offset == size - 256 && t.rows[0].size == 256);
    assert(bm_candidates_v1(p, 72, size - 1, &t, sizeof t) == BM_OK && !t.count);
    p[7] = 65;
    assert(bm_candidates_v1(p, 72, size, &t, sizeof t) == BM_INVALID);
}

static void inspect(void) {
    /* A big-endian PowerPC header, 32-bit segment, then LC_UUID. */
    uint8_t m[28 + 56 + 24] = {0};
    memcpy(m, "\xfe\xed\xfa\xce", 4);
    m[7] = 18;
    m[15] = 2;
    m[19] = 2;
    m[23] = 80;
    m[31] = 1;
    m[35] = 56;
    memcpy(m + 36, "__TEXT", 6);
    m[54] = 0x10;
    m[58] = 0x20;
    m[67] = sizeof m;
    m[87] = 0x1b;
    m[91] = 24;
    struct bm_image_v1 info;
    uint32_t offsets[3] = {11, 12, 13};
#define INSPECT(n, cap) bm_inspect_v1(m, n, sizeof m, 4096, offsets, cap, &info, sizeof info)
    assert(INSPECT(sizeof m, 1) == BM_CAPACITY && offsets[0] == 11);
    assert(INSPECT(sizeof m - 1, 2) == BM_INVALID);
    m[91] = 8;
    assert(INSPECT(sizeof m, 2) == BM_MALFORMED && offsets[1] == 12);
    m[91] = 24;
    m[67]++;
    assert(INSPECT(sizeof m, 2) == BM_FILE_RANGE);
    m[67]--;
    m[79] = 1; /* section count exceeds command space */
    assert(INSPECT(sizeof m, 2) == BM_SHORT);
    m[79] = 0;
    memset(m + 52, 0xff, 3); /* 0xffffff00 + 0x2000 crosses the 32-bit limit */
    assert(INSPECT(sizeof m, 2) == BM_ADDRESS_32);
    assert(offsets[0] == 11 && offsets[1] == 12 && offsets[2] == 13);
    memset(m + 52, 0, 3);
    m[54] = 0x10;
    assert(INSPECT(sizeof m, 2) == BM_OK);
    assert(info.cpu == 18 && info.big_endian == 1 && info.width == 32);
    assert(info.base == 4096 && info.span == 8192);
    assert(!offsets[0] && offsets[1] == 56 && offsets[2] == 13);
#undef INSPECT
}

/* Little-endian, deliberately unaligned ARM64 metadata. The extra record
 * tests both a late failure and the distinction between commands and segments. */
static void limits(void) {
    enum { n = BM_MAX_SEGMENTS, bytes = 32 + 72 * (n + 1) };
    uint8_t storage[bytes + 1] = {0};
    uint8_t *p = storage + 1;
    memcpy(p, "\xcf\xfa\xed\xfe\x0c\0\0\x01", 8);
    p[12] = 2;
    p[16] = n + 1;
    p[20] = (bytes - 32) & 255;
    p[21] = (bytes - 32) >> 8;
    for (size_t i = 0; i <= n; ++i) {
        uint8_t *cmd = p + 32 + 72 * i;
        cmd[0] = 0x19;
        cmd[4] = 72;
        cmd[26] = i;
        cmd[28] = 1; /* virtual address is above 4 GiB */
        cmd[33] = 16;
    }
    struct bm_image_v1 info = { .base = 99 };
    uint32_t offsets[n + 3];
    for (size_t i = 0; i < n + 3; ++i) offsets[i] = UINT32_MAX;
#define CHECK_LIMIT() bm_inspect_v1(p, bytes, bytes, 4096, offsets + 1, n + 1, &info, sizeof info)
    assert(CHECK_LIMIT() == BM_CAPACITY && info.base == 99);
    for (size_t i = 0; i < n + 3; ++i) assert(offsets[i] == UINT32_MAX);
    memcpy(p + 32 + 72 * n + 8, "__PAGEZERO", 10);
    assert(CHECK_LIMIT() == BM_OK);
    assert(info.cpu == 0x0100000c && info.width == 64 && !info.big_endian);
    assert(info.base == (UINT64_C(1) << 32) && info.span == (n - 1) * 65536 + 4096);
    for (size_t i = 0; i <= n; ++i) assert(offsets[i + 1] == i * 72);
    assert(offsets[0] == UINT32_MAX && offsets[n + 2] == UINT32_MAX);
#undef CHECK_LIMIT
}

static void mapping(void) {
    struct bm_request_v1 req = {0, 65536, 0, 1, 1, 0, 16384, 1};
    struct bm_layout_v1 l;
    assert(bm_layout_v1(NULL, sizeof req, &l, sizeof l) == BM_INVALID);
    assert(bm_layout_v1(&req, sizeof req, &l, sizeof l) == BM_OK);
    assert(!l.copy && l.zero_start == 1 && l.zero_end == 16384 && l.anonymous_start == 16384);
    req.slice_offset = 64;
    assert(bm_layout_v1(&req, sizeof req, &l, sizeof l) == BM_OK);
    assert(l.copy && l.zero_end == 65536 && l.file_offset == 64);
    req.address = UINT64_MAX;
    assert(bm_layout_v1(&req, sizeof req, &l, sizeof l) == BM_INVALID);
    struct bm_run_v1 ranges[] = {{0, 2, 5, 0}, {1, 3, 3, 0}};
    struct bm_run_v1 out[4];
    size_t count = 42;
    assert(bm_protections_v1(ranges, 2, out, 3, &count) == BM_CAPACITY && count == 42);
    assert(bm_protections_v1(ranges, 2, out, 4, &count) == BM_OK && count == 3);
    assert(out[0].bits == 5 && out[1].bits == 7 && out[2].bits == 3);
    assert(out[1].start == 1 && out[1].end == 2);
}

#ifdef __ANDROID__
/* Let Bionic supply the page size. Compare it with the kernel's aux vector
 * and use it to split a partial file page from an anonymous suffix. */
static void android_pages(void) {
    const long size = sysconf(_SC_PAGESIZE);
    assert(size > 0 && (unsigned long)size == getauxval(AT_PAGESZ));
    const uint64_t p = (uint64_t)size;
    struct bm_request_v1 req = {p, 2*p - 1, 0, p - 1, p - 1, 0, p, 1};
    struct bm_layout_v1 l;
    assert(bm_layout_v1(&req, sizeof req, &l, sizeof l) == BM_OK);
    assert(!l.copy && l.page_start == p && l.page_end == 3*p);
    assert(l.zero_start == 2*p - 1 && l.zero_end == 2*p && l.anonymous_start == 2*p);
}
#endif

int main(void) {
    candidates();
    inspect();
    limits();
    mapping();
#ifdef __ANDROID__
    android_pages();
#endif
    return 0;
}
