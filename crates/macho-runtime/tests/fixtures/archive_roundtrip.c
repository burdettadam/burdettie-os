// Source-owned 64-bit Mach-O fixture. Only the public libarchive C ABI is used.
// No SDK, host headers, files on disk or external filter programs are needed.
struct archive;
struct archive_entry;
extern int archive_version_number(void);
extern struct archive *archive_write_new(void);
extern int archive_write_set_format_ustar(struct archive *);
extern int archive_write_add_filter_gzip(struct archive *);
extern int archive_write_open_memory(struct archive *, void *, unsigned long, unsigned long *);
extern struct archive_entry *archive_entry_new(void);
extern void archive_entry_set_pathname(struct archive_entry *, const char *);
extern void archive_entry_set_size(struct archive_entry *, long long);
extern void archive_entry_set_mode(struct archive_entry *, unsigned int);
extern int archive_write_header(struct archive *, struct archive_entry *);
extern long archive_write_data(struct archive *, const void *, unsigned long);
extern void archive_entry_free(struct archive_entry *);
extern int archive_write_close(struct archive *);
extern int archive_write_free(struct archive *);
extern struct archive *archive_read_new(void);
extern int archive_read_support_filter_gzip(struct archive *);
extern int archive_read_support_format_tar(struct archive *);
extern int archive_read_open_memory(struct archive *, const void *, unsigned long);
extern int archive_read_next_header(struct archive *, struct archive_entry **);
extern long archive_read_data(struct archive *, void *, unsigned long);
extern int archive_read_free(struct archive *);

static int ready;
static unsigned char buffer[16384];

__attribute__((constructor)) static void before_main(void) {
    ready = ready == 0 && archive_version_number() > 0 ? 1 : -1;
}

int main(void) {
    static const char input[] = "Burdettie Mach-O";
    char output[sizeof(input)];
    unsigned long used = 0;
    if (ready != 1) return 1;
    struct archive *writer = archive_write_new();
    if (!writer || archive_write_set_format_ustar(writer) ||
        archive_write_add_filter_gzip(writer) ||
        archive_write_open_memory(writer, buffer, sizeof(buffer), &used)) return 2;
    struct archive_entry *entry = archive_entry_new();
    if (!entry) return 3;
    archive_entry_set_pathname(entry, "message");
    archive_entry_set_mode(entry, 0100644);
    archive_entry_set_size(entry, sizeof(input));
    if (archive_write_header(writer, entry) ||
        archive_write_data(writer, input, sizeof(input)) != sizeof(input)) return 4;
    archive_entry_free(entry);
    if (archive_write_close(writer) || archive_write_free(writer)) return 5;
    if (used < 2 || buffer[0] != 0x1f || buffer[1] != 0x8b) return 6;

    struct archive *reader = archive_read_new();
    if (!reader || archive_read_support_format_tar(reader) ||
        archive_read_support_filter_gzip(reader) ||
        archive_read_open_memory(reader, buffer, used)) return 7;
    if (archive_read_next_header(reader, &entry) ||
        archive_read_data(reader, output, sizeof(output)) != sizeof(output)) return 8;
    for (unsigned i = 0; i < sizeof(input); ++i)
        if (input[i] != output[i]) return 9;
    if (archive_read_next_header(reader, &entry) != 1 || archive_read_free(reader)) return 10;
    return 0;
}
