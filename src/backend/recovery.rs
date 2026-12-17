//! Native filesystem-aware recovery from image files.
//!
//! This is deliberately separate from the PhotoRec carve engine: supported
//! filesystems are parsed directly and recovered with their original names and
//! directory layout. NTFS is handled by the pure-Rust MFT parser in `ntfs.rs`.
//! Other filesystems are detected so the UI can explain that they need the
//! carve fallback.

use crate::backend::ntfs::{self, FileReader, NtfsVolume, RecoverParams};
use crate::backend::worker::WorkerEvent;
use crossbeam_channel::Sender;
use std::cell::Cell;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filesystem {
    Ntfs,
    Fat,
    ExFat,
    Ext,
    Unknown,
}

impl Filesystem {
    pub fn name(self) -> &'static str {
        match self {
            Filesystem::Ntfs => "NTFS",
            Filesystem::Fat => "FAT12/16/32",
            Filesystem::ExFat => "exFAT",
            Filesystem::Ext => "ext2/3/4",
            Filesystem::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone)]
pub struct RecoveryReport {
    pub files: u64,
    pub filesystem: Filesystem,
    /// Byte offset of the filesystem inside the image (0 for a partition image).
    pub offset: u64,
    pub out_root: PathBuf,
}

fn classify_boot(boot: &[u8]) -> Filesystem {
    if boot.len() >= 11 && &boot[3..11] == b"NTFS    " {
        return Filesystem::Ntfs;
    }
    if boot.len() >= 0x57
        && (&boot[0x36..0x3B] == b"FAT12"
            || &boot[0x36..0x3B] == b"FAT16"
            || &boot[0x52..0x57] == b"FAT32")
    {
        return Filesystem::Fat;
    }
    if boot.len() >= 0x0B && &boot[0x03..0x0B] == b"EXFAT   " {
        return Filesystem::ExFat;
    }
    if boot.len() >= 0x43A && u16::from_le_bytes([boot[0x438], boot[0x439]]) == 0xEF53 {
        return Filesystem::Ext;
    }
    Filesystem::Unknown
}

pub fn detect_filesystem(image: &Path) -> Result<Filesystem, String> {
    let mut file = std::fs::File::open(image)
        .map_err(|e| format!("cannot open {}: {}", image.display(), e))?;
    let mut boot = [0u8; 512];
    file.read_exact(&mut boot)
        .map_err(|e| format!("cannot read boot sector from {}: {}", image.display(), e))?;
    Ok(classify_boot(&boot))
}

fn open_ntfs(image: &Path, offset: u64) -> Result<NtfsVolume<FileReader>, String> {
    let reader =
        FileReader::new(image).map_err(|e| format!("cannot open {}: {}", image.display(), e))?;
    NtfsVolume::open(reader, offset, 512)
        .map_err(|e| format!("not an NTFS filesystem at byte {}: {}", offset, e))
}

fn read_at(file: &mut std::fs::File, offset: u64, buf: &mut [u8]) -> bool {
    use std::io::{Seek, SeekFrom};
    file.seek(SeekFrom::Start(offset)).is_ok() && file.read_exact(buf).is_ok()
}

/// Find NTFS on the four primary MBR partitions or in a GPT partition array.
/// This lets whole-disk images made with `dd` work as well as partition images
/// produced by the imaging page.
fn find_ntfs_partition(image: &Path) -> Option<(NtfsVolume<FileReader>, u64)> {
    let mut file = std::fs::File::open(image).ok()?;
    let mut mbr = [0u8; 512];
    if !read_at(&mut file, 0, &mut mbr) {
        return None;
    }
    if mbr[510] == 0x55 && mbr[511] == 0xAA {
        for i in 0..4 {
            let base = 0x1BE + i * 16;
            let ptype = mbr[base + 4];
            let lba =
                u32::from_le_bytes([mbr[base + 8], mbr[base + 9], mbr[base + 10], mbr[base + 11]])
                    as u64;
            let sectors = u32::from_le_bytes([
                mbr[base + 12],
                mbr[base + 13],
                mbr[base + 14],
                mbr[base + 15],
            ]) as u64;
            if ptype == 0 || lba == 0 || sectors == 0 {
                continue;
            }
            let offset = lba.checked_mul(512)?;
            if let Ok(volume) = open_ntfs(image, offset) {
                return Some((volume, offset));
            }
        }
    }

    // GPT: header at LBA 1, partition entry array at `entry_lba`.
    let mut gpt = [0u8; 512];
    if read_at(&mut file, 512, &mut gpt) && &gpt[0..8] == b"EFI PART" {
        let entry_lba = u64::from_le_bytes(gpt[0x48..0x50].try_into().ok()?);
        let entry_count = u32::from_le_bytes(gpt[0x50..0x54].try_into().ok()?);
        let entry_size = u32::from_le_bytes(gpt[0x54..0x58].try_into().ok()?);
        if entry_size >= 128 && entry_size <= 4096 && entry_count > 0 && entry_count < 4096 {
            let total = entry_size as usize * entry_count as usize;
            let mut entries = vec![0u8; total];
            if read_at(&mut file, entry_lba.checked_mul(512)?, &mut entries) {
                for i in 0..entry_count as usize {
                    let base = i * entry_size as usize;
                    if entries[base..base + 16].iter().all(|&b| b == 0) {
                        continue;
                    }
                    let first_lba =
                        u64::from_le_bytes(entries[base + 0x20..base + 0x28].try_into().ok()?);
                    let last_lba =
                        u64::from_le_bytes(entries[base + 0x28..base + 0x30].try_into().ok()?);
                    if first_lba == 0 || last_lba < first_lba {
                        continue;
                    }
                    let offset = first_lba.checked_mul(512)?;
                    if let Ok(volume) = open_ntfs(image, offset) {
                        return Some((volume, offset));
                    }
                }
            }
        }
    }
    None
}

/// Recover an image using the native NTFS parser.
///
/// Files are written under `<output_dir>/recup_dir.1`, preserving the NTFS
/// directory tree. `is_stopped` is polled while the MFT is scanned.
pub fn recover_image(
    image: &Path,
    output_dir: &Path,
    event_sender: &Sender<WorkerEvent>,
    is_stopped: &mut dyn FnMut() -> bool,
) -> Result<RecoveryReport, String> {
    let (volume, offset) = match open_ntfs(image, 0) {
        Ok(v) => (v, 0),
        Err(_) => match find_ntfs_partition(image) {
            Some((v, off)) => (v, off),
            None => {
                let fs = detect_filesystem(image).unwrap_or(Filesystem::Unknown);
                return Err(match fs {
                    Filesystem::Unknown => "Native recovery found no NTFS filesystem \
                         (checked offset 0 and MBR partitions). Enable \
                         \"Carve with PhotoRec\" to recover this image."
                        .to_string(),
                    other => format!(
                        "Native recovery supports NTFS images; detected {}. \
                         Enable \"Carve with PhotoRec\" to recover this image.",
                        other.name()
                    ),
                });
            }
        },
    };
    // The per-offset error is intentionally replaced by the detected
    // filesystem message, which is more useful to the user.

    let out_root = output_dir.join("recup_dir.1");
    std::fs::create_dir_all(&out_root)
        .map_err(|e| format!("cannot create {}: {}", out_root.display(), e))?;

    let total_records = volume.record_count().max(1);
    let files = Cell::new(0u64);
    let mut last_units = 0u64;
    let mut file_pass = false;

    let mut on_file = |path: &str, size: u64| {
        files.set(files.get() + 1);
        let name = path.rsplit('/').next().unwrap_or(path);
        let ext = Path::new(name)
            .extension()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let _ = event_sender.send(WorkerEvent::FileFound {
            filename: path.to_string(),
            extension: ext,
            size,
        });
    };

    let mut progress = |units: u64, current: &str| {
        // Pass 1 reports MFT record offsets; pass 2 reports recovered files,
        // which is a smaller counter. Use that transition to show a full bar.
        if units < last_units {
            file_pass = true;
        }
        last_units = units;
        let percent = if file_pass {
            99
        } else {
            ((units.saturating_mul(100)) / total_records).min(99) as u32
        };
        let label = if current.is_empty() {
            format!("NTFS: {} MFT records", units)
        } else {
            format!("NTFS: {}", current)
        };
        let _ = event_sender.send(WorkerEvent::ProgressUpdate {
            percent,
            current_file: label,
            files_found: files.get(),
        });
    };

    let params = RecoverParams {
        filter: None,
        out_root: &out_root,
    };
    let result = ntfs::recover(&volume, &params, &mut progress, &mut on_file, is_stopped)
        .map_err(|e| format!("NTFS recovery failed: {}", e))?;

    let _ = event_sender.send(WorkerEvent::ProgressUpdate {
        percent: 100,
        current_file: format!("NTFS: {} files recovered", result.files),
        files_found: result.files,
    });

    Ok(RecoveryReport {
        files: result.files,
        filesystem: Filesystem::Ntfs,
        offset,
        out_root,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_ntfs_boot_sector() {
        let mut b = vec![0u8; 512];
        b[3..11].copy_from_slice(b"NTFS    ");
        assert_eq!(classify_boot(&b), Filesystem::Ntfs);
    }

    #[test]
    fn classifies_fat_boot_sector() {
        let mut b = vec![0u8; 512];
        b[0x36..0x3B].copy_from_slice(b"FAT16");
        assert_eq!(classify_boot(&b), Filesystem::Fat);
    }

    #[test]
    fn detects_real_ntfs_image() {
        let img = Path::new("/tmp/opencode/ntfs.img");
        if !img.exists() {
            eprintln!("skipping: {img:?} missing");
            return;
        }
        assert_eq!(detect_filesystem(img).unwrap(), Filesystem::Ntfs);
    }

    #[test]
    fn recovers_real_ntfs_image() {
        let img = Path::new("/tmp/opencode/ntfs.img");
        if !img.exists() {
            eprintln!("skipping: {img:?} missing");
            return;
        }
        let out = std::env::temp_dir().join("nozomu_native_image_recovery");
        let _ = std::fs::remove_dir_all(&out);
        let (tx, _rx) = crossbeam_channel::unbounded();
        let mut stop = || false;
        let report = recover_image(img, &out, &tx, &mut stop).expect("native recovery");
        assert_eq!(report.filesystem, Filesystem::Ntfs);
        assert!(report.files > 0, "expected recovered files");
        assert!(report.out_root.exists());
        let _ = std::fs::remove_dir_all(&out);
    }
}
