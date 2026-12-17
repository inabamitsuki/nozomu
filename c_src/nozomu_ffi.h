#ifndef NOZOMU_FFI_H
#define NOZOMU_FFI_H

#include <stdint.h>
#include <stddef.h>
#include <sys/types.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef void (*nozomu_progress_cb)(int percent, const char *current_file,
    uint64_t files_found, void *user_data);

typedef void (*nozomu_file_found_cb)(const char *filename, const char *extension,
    uint64_t size, void *user_data);

typedef int (*nozomu_log_cb)(const char *message, void *user_data);

typedef void (*nozomu_extension_cb)(const char *extension, void *user_data);

typedef struct nozomu_ctx nozomu_ctx_t;

/* Run the NTFS structure pass. Called from the C scan thread when the
 * partition is NTFS and fs_pass is enabled. The implementation reads sectors
 * through nozomu_pread() and marks used space with nozomu_mark_used_ranges().
 * Returns the number of files recovered. */
typedef uint64_t (*nozomu_ntfs_unformat_cb)(nozomu_ctx_t *ctx,
    const char *recup_dir, uint32_t dir_num, const char *dir_filter,
    uint64_t part_offset, uint64_t part_size, uint32_t sector_size,
    void *user_data);

typedef struct {
    nozomu_progress_cb progress;
    nozomu_file_found_cb file_found;
    nozomu_log_cb log_msg;
    nozomu_ntfs_unformat_cb ntfs_unformat;
    void *user_data;
} nozomu_callbacks_t;

typedef struct {
    uint64_t offset;
    uint64_t size;
    uint32_t blocksize;
    char fsname[128];
} nozomu_partition_info_t;

typedef struct {
    uint64_t offset;
    uint64_t size;
} nozomu_range_t;

nozomu_ctx_t *nozomu_init(void);

int nozomu_start_scan(nozomu_ctx_t *ctx, const char *device_path,
    const char *output_dir, nozomu_callbacks_t callbacks,
    uint64_t part_offset, uint64_t part_size);
/* If part_offset == 0 and part_size == 0, scan the whole disk */

int nozomu_is_running(nozomu_ctx_t *ctx);

/* Non-zero when a stop has been requested (for long-running passes that check
 * from inside a callback). */
int nozomu_stop_requested(nozomu_ctx_t *ctx);

void nozomu_stop(nozomu_ctx_t *ctx);

void nozomu_destroy(nozomu_ctx_t *ctx);

void nozomu_log_set_callback(nozomu_ctx_t *ctx, nozomu_log_cb cb, void *user_data);

/* Enumerate every file extension the scan engine knows about (file_hint list). */
void nozomu_enumerate_extensions(nozomu_extension_cb cb, void *user_data);

/* Restrict recovery to the listed extensions. Passing NULL or count==0 resets
 * to the engine defaults (every format enabled by default). */
void nozomu_set_file_filter(const char * const *extensions, size_t count);

/* Enable/disable the brute-force fragmented-file reassembly pass.
 * enabled != 0 raises paranoia to 2 so the engine's photorec_bf runs after
 * the normal carve; enabled == 0 restores paranoia 1 (contiguous carve only).
 * Returns 0 on success, -1 if the scan is already running. */
int nozomu_set_frag_reassembly(nozomu_ctx_t *ctx, int enabled);

/* Enable/disable the filesystem-structure pass. When enabled, files are first
 * recovered by following the filesystem structure (FAT cluster table / NTFS
 * MFT; exact names, fragmentation handled, clusters removed from the carve
 * space) before the normal carve runs. No-op on other partitions.
 * Returns 0 on success, -1 if the scan is already running. */
int nozomu_set_filesystem_pass(nozomu_ctx_t *ctx, int enabled);

/* Restrict the filesystem-structure pass to a single directory (Windows
 * style path, e.g. "\\Documents"). Only files under that path are recovered
 * by the structure pass. Pass NULL or "" to recover the whole volume.
 * Returns 0 on success, -1 if the scan is already running. */
int nozomu_set_directory_filter(nozomu_ctx_t *ctx, const char *dir_path);

/* Read 'count' bytes at absolute byte 'offset' through the scan disk.
 * Returns the number of bytes read, or -1 on error. Short reads are possible. */
ssize_t nozomu_pread(nozomu_ctx_t *ctx, uint64_t offset,
    unsigned char *buf, size_t count);

/* Remove the given absolute byte ranges from the carve search space, so the
 * carve pass skips them. 'ranges' is an array of (offset,size) pairs.
 * Safe to call only from the scan thread (or the ntfs_unformat callback). */
void nozomu_mark_used_ranges(nozomu_ctx_t *ctx, const nozomu_range_t *ranges,
    size_t count);

#ifdef __cplusplus
}
#endif

#endif
