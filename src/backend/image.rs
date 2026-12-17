//! Native disk imaging.
//!
//! Writes either a plain raw image, split raw parts, or a chunked container
//! compressed with zlib. Every image gets a sidecar manifest (`*.manifest.json`)
//! describing the parts, checksums and any unreadable sectors. Compressed and
//! split images can be materialized back to a temporary raw file for scanning;
//! the C engine only knows how to read a single seekable file.

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::raw::{c_int, c_uint, c_ulong};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const BLOCK_SIZE: usize = 4 * 1024 * 1024;
const SECTOR_SIZE: usize = 512;
const MAGIC: &[u8; 4] = b"KFI1";
const VERSION: u16 = 1;
const HEADER_LEN: usize = 40;
const RECORD_LEN: usize = 14;
const CODEC_RAW: u8 = 0;
const CODEC_ZLIB: u8 = 1;
const FLAG_HOLE: u8 = 0x01;

extern "C" {
    fn compress2(
        dest: *mut u8,
        dest_len: *mut c_ulong,
        source: *const u8,
        source_len: c_ulong,
        level: c_int,
    ) -> c_int;
    fn uncompress(
        dest: *mut u8,
        dest_len: *mut c_ulong,
        source: *const u8,
        source_len: c_ulong,
    ) -> c_int;
    fn compressBound(source_len: c_ulong) -> c_ulong;
    fn crc32(crc: c_ulong, buf: *const u8, len: c_uint) -> c_ulong;
}

fn crc32_of(data: &[u8]) -> u32 {
    unsafe { crc32(0, data.as_ptr(), data.len() as c_uint) as u32 }
}

fn deflate_block(src: &[u8]) -> Option<Vec<u8>> {
    let bound = unsafe { compressBound(src.len() as c_ulong) } as usize;
    let mut out = vec![0u8; bound.max(1)];
    let mut out_len = out.len() as c_ulong;
    let rc = unsafe {
        compress2(
            out.as_mut_ptr(),
            &mut out_len,
            src.as_ptr(),
            src.len() as c_ulong,
            6,
        )
    };
    if rc == 0 {
        out.truncate(out_len as usize);
        Some(out)
    } else {
        None
    }
}

fn inflate_block(src: &[u8], raw_len: usize) -> Option<Vec<u8>> {
    let mut out = vec![0u8; raw_len];
    let mut out_len = raw_len as c_ulong;
    let rc = unsafe {
        uncompress(
            out.as_mut_ptr(),
            &mut out_len,
            src.as_ptr(),
            src.len() as c_ulong,
        )
    };
    if rc == 0 && out_len as usize == raw_len {
        Some(out)
    } else {
        None
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorRange {
    pub offset: u64,
    pub size: u64,
}

fn push_error(errors: &mut Vec<ErrorRange>, offset: u64, size: u64) {
    if let Some(last) = errors.last_mut() {
        if offset <= last.offset + last.size {
            let end = (offset + size).max(last.offset + last.size);
            last.size = end - last.offset;
            return;
        }
    }
    errors.push(ErrorRange { offset, size });
}

#[derive(Debug, Clone)]
pub struct ImageOptions {
    /// Device or image to copy.
    pub source: PathBuf,
    /// First byte of the source to copy (partition offset).
    pub source_offset: u64,
    /// Number of bytes to copy (partition size, or whole-device capacity).
    pub source_size: u64,
    /// Destination base path. Split parts append `.001`, `.002`, ...
    pub dest: PathBuf,
    /// 0 disables splitting.
    pub part_size: u64,
    /// Compress blocks with zlib.
    pub compress: bool,
    /// Store all-zero blocks as holes (container only).
    pub sparse: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ImageManifest {
    format: String,
    version: u32,
    source: String,
    source_size: u64,
    block_size: u32,
    compressed: bool,
    sparse: bool,
    part_size: u64,
    parts: Vec<String>,
    crc32: u32,
    errors: Vec<ErrorRange>,
    created_unix: u64,
}

/// Result of preparing an image for the C scan engine.
pub struct PreparedImage {
    pub path: PathBuf,
    pub temporary: bool,
}

struct PartWriter {
    base: PathBuf,
    dir: PathBuf,
    part_size: u64,
    split: bool,
    index: u32,
    current: Option<File>,
    current_written: u64,
    parts: Vec<String>,
}

impl PartWriter {
    fn new(dest: &Path, part_size: u64) -> Self {
        let dir = dest
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        Self {
            base: dest.to_path_buf(),
            dir,
            part_size,
            split: part_size > 0,
            index: 0,
            current: None,
            current_written: 0,
            parts: Vec::new(),
        }
    }

    fn next_part(&mut self) -> io::Result<()> {
        self.close_current();
        self.index += 1;
        let path = if self.split {
            PathBuf::from(format!("{}.{:03}", self.base.display(), self.index))
        } else {
            self.base.clone()
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("image.{:03}", self.index));
        self.parts.push(name);
        self.current = Some(File::create(&path)?);
        self.current_written = 0;
        Ok(())
    }

    fn write_all(&mut self, mut data: &[u8]) -> io::Result<()> {
        while !data.is_empty() {
            if self.current.is_none() {
                self.next_part()?;
            }
            let space = if self.split {
                self.part_size - self.current_written
            } else {
                u64::MAX
            };
            let take = (data.len() as u64).min(space) as usize;
            if let Some(file) = self.current.as_mut() {
                file.write_all(&data[..take])?;
            }
            self.current_written += take as u64;
            data = &data[take..];
            if self.split && self.current_written >= self.part_size {
                self.close_current();
            }
        }
        Ok(())
    }

    fn close_current(&mut self) {
        if let Some(mut file) = self.current.take() {
            let _ = file.flush();
        }
    }

    fn finish(&mut self) {
        self.close_current();
    }

    fn abort(&mut self) {
        self.close_current();
        for name in &self.parts {
            let _ = std::fs::remove_file(self.dir.join(name));
        }
    }
}

fn build_header(
    source_size: u64,
    part_size: u64,
    compress: bool,
    sparse: bool,
) -> [u8; HEADER_LEN] {
    let mut h = [0u8; HEADER_LEN];
    h[0..4].copy_from_slice(MAGIC);
    h[4..6].copy_from_slice(&VERSION.to_le_bytes());
    h[6..8].copy_from_slice(&(HEADER_LEN as u16).to_le_bytes());
    h[8..12].copy_from_slice(&(BLOCK_SIZE as u32).to_le_bytes());
    let mut flags = 0u32;
    if compress {
        flags |= 1;
    }
    if sparse {
        flags |= 2;
    }
    h[12..16].copy_from_slice(&flags.to_le_bytes());
    h[16..24].copy_from_slice(&source_size.to_le_bytes());
    h[24..32].copy_from_slice(&part_size.to_le_bytes());
    let crc = crc32_of(&h[..36]);
    h[36..40].copy_from_slice(&crc.to_le_bytes());
    h
}

/// Read one block, falling back to sector-sized reads. Unreadable sectors are
/// zero-filled and recorded in `errors` instead of aborting the image.
fn read_block(source: &File, offset: u64, len: usize, errors: &mut Vec<ErrorRange>) -> Vec<u8> {
    let mut buf = vec![0u8; len];
    if source.read_exact_at(&mut buf, offset).is_ok() {
        return buf;
    }
    let mut pos = 0usize;
    while pos < len {
        let n = (len - pos).min(SECTOR_SIZE);
        match source.read_at(&mut buf[pos..pos + n], offset + pos as u64) {
            Ok(read) if read == n => {}
            _ => {
                for b in &mut buf[pos..pos + n] {
                    *b = 0;
                }
                push_error(errors, offset + pos as u64, n as u64);
            }
        }
        pos += n;
    }
    buf
}

fn manifest_path(dest: &Path) -> PathBuf {
    PathBuf::from(format!("{}.manifest.json", dest.display()))
}

fn temp_scan_path(manifest: &Path) -> PathBuf {
    let dir = manifest.parent().unwrap_or_else(|| Path::new("."));
    dir.join(format!(".nozomu-scan-{}.raw", std::process::id()))
}

/// Create the image described by `opts`. Returns the manifest path.
pub fn create_image(
    opts: &ImageOptions,
    on_progress: &mut dyn FnMut(u64, u64, u64),
    is_stopped: &dyn Fn() -> bool,
) -> Result<PathBuf, String> {
    if opts.source_size == 0 {
        return Err("cannot determine source size".to_string());
    }
    if let Some(parent) = opts.dest.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create {}: {}", parent.display(), e))?;
        }
    }

    // Remove parts from a previous image at the same destination so stale
    // fragments are not mistaken for part of the new image.
    let old_manifest = manifest_path(&opts.dest);
    if let Ok(bytes) = std::fs::read(&old_manifest) {
        if let Ok(old) = serde_json::from_slice::<ImageManifest>(&bytes) {
            let dir = old_manifest.parent().unwrap_or_else(|| Path::new("."));
            for name in old.parts {
                let _ = std::fs::remove_file(dir.join(name));
            }
        }
    }
    let _ = std::fs::remove_file(&old_manifest);

    let source = File::open(&opts.source)
        .map_err(|e| format!("cannot open {}: {}", opts.source.display(), e))?;
    let container = opts.compress || opts.sparse;
    let mut writer = PartWriter::new(&opts.dest, opts.part_size);
    let mut errors: Vec<ErrorRange> = Vec::new();
    let mut running_crc = 0u32;

    if container {
        let header = build_header(opts.source_size, opts.part_size, opts.compress, opts.sparse);
        if let Err(e) = writer.write_all(&header) {
            writer.abort();
            return Err(format!("cannot write image header: {}", e));
        }
    }

    let mut copied = 0u64;
    let mut last_report = 0u64;
    while copied < opts.source_size {
        if is_stopped() {
            writer.abort();
            return Err("image creation cancelled by user".to_string());
        }
        let raw_len = (opts.source_size - copied).min(BLOCK_SIZE as u64) as usize;
        let block = read_block(&source, opts.source_offset + copied, raw_len, &mut errors);
        running_crc = unsafe {
            crc32(
                running_crc as c_ulong,
                block.as_ptr(),
                block.len() as c_uint,
            ) as u32
        };

        let write_result = if !container {
            writer.write_all(&block)
        } else {
            let all_zero = opts.sparse && block.iter().all(|&b| b == 0);
            if all_zero {
                let mut rec = [0u8; RECORD_LEN];
                rec[0..4].copy_from_slice(&(raw_len as u32).to_le_bytes());
                rec[4..8].copy_from_slice(&0u32.to_le_bytes());
                rec[8] = CODEC_RAW;
                rec[9] = FLAG_HOLE;
                rec[10..14].copy_from_slice(&crc32_of(&block).to_le_bytes());
                writer.write_all(&rec)
            } else {
                let compressed = if opts.compress {
                    deflate_block(&block).filter(|c| c.len() < block.len())
                } else {
                    None
                };
                let (codec, payload) = match compressed {
                    Some(c) => (CODEC_ZLIB, c),
                    None => (CODEC_RAW, block.clone()),
                };
                let mut rec = [0u8; RECORD_LEN];
                rec[0..4].copy_from_slice(&(raw_len as u32).to_le_bytes());
                rec[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
                rec[8] = codec;
                rec[9] = 0;
                rec[10..14].copy_from_slice(&crc32_of(&block).to_le_bytes());
                writer
                    .write_all(&rec)
                    .and_then(|_| writer.write_all(&payload))
            }
        };
        if let Err(e) = write_result {
            writer.abort();
            return Err(format!("cannot write image: {}", e));
        }

        copied += raw_len as u64;
        if copied == opts.source_size || copied - last_report >= 64 * 1024 * 1024 {
            on_progress(copied, opts.source_size, errors.len() as u64);
            last_report = copied;
        }
    }
    writer.finish();

    let format = if !container {
        if writer.split {
            "raw-split"
        } else {
            "raw"
        }
    } else {
        "kfi"
    };
    let manifest = ImageManifest {
        format: format.to_string(),
        version: VERSION as u32,
        source: opts.source.display().to_string(),
        source_size: opts.source_size,
        block_size: BLOCK_SIZE as u32,
        compressed: opts.compress,
        sparse: opts.sparse,
        part_size: opts.part_size,
        parts: writer.parts.clone(),
        crc32: running_crc,
        errors,
        created_unix: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    };
    let mp = manifest_path(&opts.dest);
    let json = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| format!("cannot serialize manifest: {}", e))?;
    let tmp = PathBuf::from(format!("{}.tmp", mp.display()));
    std::fs::write(&tmp, json).map_err(|e| format!("cannot write {}: {}", tmp.display(), e))?;
    std::fs::rename(&tmp, &mp).map_err(|e| format!("cannot write {}: {}", mp.display(), e))?;
    Ok(mp)
}

fn manifest_for(path: &Path) -> Option<PathBuf> {
    if path.extension().and_then(|e| e.to_str()) == Some("json") {
        return Some(path.to_path_buf());
    }
    // A single-file image keeps its manifest next to it (`disk.dd.manifest.json`),
    // so selecting the image itself must still find the manifest.
    let sibling = PathBuf::from(format!("{}.manifest.json", path.display()));
    if sibling.exists() {
        return Some(sibling);
    }
    let numeric_part = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.len() == 3 && e.chars().all(|c| c.is_ascii_digit()))
        .unwrap_or(false);
    if numeric_part {
        let base = path.with_extension("");
        let candidate = PathBuf::from(format!("{}.manifest.json", base.display()));
        if candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

/// Whether `path` looks like a manifest or a split part, rather than a plain
/// image/device. Used to decide whether a prepare failure is fatal.
pub fn is_image_set_path(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()) == Some("json") || manifest_for(path).is_some()
}

fn concat_parts(parts: &[PathBuf], out_path: &Path) -> Result<(), String> {
    let mut out = File::create(out_path)
        .map_err(|e| format!("cannot create {}: {}", out_path.display(), e))?;
    for part in parts {
        let mut input = File::open(part)
            .map_err(|e| format!("cannot open image part {}: {}", part.display(), e))?;
        io::copy(&mut input, &mut out)
            .map_err(|e| format!("cannot assemble image part {}: {}", part.display(), e))?;
    }
    out.flush()
        .map_err(|e| format!("cannot flush {}: {}", out_path.display(), e))?;
    Ok(())
}

struct ChainedReader {
    files: Vec<File>,
    index: usize,
}

impl Read for ChainedReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.index >= self.files.len() {
                return Ok(0);
            }
            match self.files[self.index].read(buf) {
                Ok(0) => self.index += 1,
                Ok(n) => return Ok(n),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
    }
}

fn materialize_container(parts: &[PathBuf], out_path: &Path) -> Result<(), String> {
    let files = parts
        .iter()
        .map(File::open)
        .collect::<io::Result<Vec<_>>>()
        .map_err(|e| format!("cannot open image part: {}", e))?;
    let mut input = ChainedReader { files, index: 0 };
    let mut header = [0u8; HEADER_LEN];
    input
        .read_exact(&mut header)
        .map_err(|e| format!("cannot read image header: {}", e))?;
    if &header[0..4] != MAGIC {
        return Err("not a Nozomu image container".to_string());
    }
    let version = u16::from_le_bytes([header[4], header[5]]);
    if version != VERSION {
        return Err(format!("unsupported image version {}", version));
    }
    let header_len = u16::from_le_bytes([header[6], header[7]]) as usize;
    if header_len < HEADER_LEN || header_len > 64 * 1024 {
        return Err("invalid image header length".to_string());
    }
    let stored_crc = u32::from_le_bytes([header[36], header[37], header[38], header[39]]);
    if crc32_of(&header[..36]) != stored_crc {
        return Err("image header checksum mismatch".to_string());
    }
    if header_len > HEADER_LEN {
        let mut extra = vec![0u8; header_len - HEADER_LEN];
        input
            .read_exact(&mut extra)
            .map_err(|e| format!("cannot read image header: {}", e))?;
    }
    let source_size = u64::from_le_bytes(header[16..24].try_into().unwrap());

    let mut out = File::create(out_path)
        .map_err(|e| format!("cannot create {}: {}", out_path.display(), e))?;
    let mut written = 0u64;
    while written < source_size {
        let mut rec = [0u8; RECORD_LEN];
        input
            .read_exact(&mut rec)
            .map_err(|e| format!("cannot read image block: {}", e))?;
        let raw_len = u32::from_le_bytes(rec[0..4].try_into().unwrap()) as usize;
        let stored_len = u32::from_le_bytes(rec[4..8].try_into().unwrap()) as usize;
        let codec = rec[8];
        let flags = rec[9];
        let expected_crc = u32::from_le_bytes(rec[10..14].try_into().unwrap());
        if raw_len == 0 || written + raw_len as u64 > source_size {
            return Err("corrupt image block length".to_string());
        }
        let mut payload = vec![0u8; stored_len];
        if stored_len > 0 {
            input
                .read_exact(&mut payload)
                .map_err(|e| format!("cannot read image block: {}", e))?;
        }
        let raw = if flags & FLAG_HOLE != 0 {
            vec![0u8; raw_len]
        } else if codec == CODEC_ZLIB {
            inflate_block(&payload, raw_len)
                .ok_or_else(|| "corrupt compressed image block".to_string())?
        } else {
            if payload.len() != raw_len {
                return Err("corrupt image block length".to_string());
            }
            payload
        };
        if crc32_of(&raw) != expected_crc {
            return Err("image block checksum mismatch".to_string());
        }
        out.write_all(&raw)
            .map_err(|e| format!("cannot write {}: {}", out_path.display(), e))?;
        written += raw_len as u64;
    }
    out.flush()
        .map_err(|e| format!("cannot flush {}: {}", out_path.display(), e))?;
    Ok(())
}

/// Turn an image path into something the C engine can scan.
///
/// A raw single-file image is returned as-is. Raw-split and compressed images
/// are materialized into a temporary raw file, which the caller must clean up.
pub fn prepare_for_scan(path: &Path) -> Result<PreparedImage, String> {
    let Some(manifest_path) = manifest_for(path) else {
        if path.exists() {
            return Ok(PreparedImage {
                path: path.to_path_buf(),
                temporary: false,
            });
        }
        return Err(format!("image not found: {}", path.display()));
    };
    let bytes = std::fs::read(&manifest_path)
        .map_err(|e| format!("cannot read {}: {}", manifest_path.display(), e))?;
    let manifest: ImageManifest =
        serde_json::from_slice(&bytes).map_err(|e| format!("invalid image manifest: {}", e))?;
    let dir = manifest_path.parent().unwrap_or_else(|| Path::new("."));
    let parts: Vec<PathBuf> = manifest.parts.iter().map(|name| dir.join(name)).collect();
    if parts.is_empty() {
        return Err("image manifest has no parts".to_string());
    }
    for part in &parts {
        if !part.exists() {
            return Err(format!("missing image part: {}", part.display()));
        }
    }
    match manifest.format.as_str() {
        "raw" => Ok(PreparedImage {
            path: parts[0].clone(),
            temporary: false,
        }),
        "raw-split" => {
            let temp = temp_scan_path(&manifest_path);
            if let Err(e) = concat_parts(&parts, &temp) {
                let _ = std::fs::remove_file(&temp);
                return Err(e);
            }
            Ok(PreparedImage {
                path: temp,
                temporary: true,
            })
        }
        "kfi" => {
            let temp = temp_scan_path(&manifest_path);
            if let Err(e) = materialize_container(&parts, &temp) {
                let _ = std::fs::remove_file(&temp);
                return Err(e);
            }
            Ok(PreparedImage {
                path: temp,
                temporary: true,
            })
        }
        other => Err(format!("unknown image format: {}", other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str, size: usize) -> (PathBuf, Vec<u8>) {
        let dir =
            std::env::temp_dir().join(format!("nozomu-image-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("source.bin");
        let mut data = vec![0u8; size];
        for (i, b) in data.iter_mut().enumerate() {
            *b = (i % 251) as u8;
        }
        // Include a long zero run so the sparse path is exercised.
        let start = size / 3;
        let end = (start + 512 * 1024).min(size);
        for b in &mut data[start..end] {
            *b = 0;
        }
        std::fs::write(&source, &data).unwrap();
        (dir, data)
    }

    fn cleanup(dir: &Path, manifest: &Path) {
        if let Ok(text) = std::fs::read_to_string(manifest) {
            if let Ok(m) = serde_json::from_str::<ImageManifest>(&text) {
                let base = manifest.parent().unwrap_or_else(|| Path::new("."));
                for part in m.parts {
                    let _ = std::fs::remove_file(base.join(part));
                }
            }
        }
        let _ = std::fs::remove_file(manifest);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn assert_manifest_roundtrip(name: &str, compress: bool, part_size: u64) {
        let (dir, data) = fixture(name, 9 * 1024 * 1024 + 123);
        let source = dir.join("source.bin");
        let dest = dir.join("image.dd");
        let opts = ImageOptions {
            source: source.clone(),
            source_offset: 0,
            source_size: data.len() as u64,
            dest: dest.clone(),
            part_size,
            compress,
            sparse: compress,
        };
        let mut progress_calls = 0u32;
        let mut on_progress = |_: u64, _: u64, _: u64| progress_calls += 1;
        let manifest = create_image(&opts, &mut on_progress, &|| false).expect("create image");
        assert!(progress_calls > 0);
        let prepared = prepare_for_scan(&manifest).expect("prepare image");
        let got = std::fs::read(&prepared.path).expect("read prepared image");
        assert_eq!(got, data, "roundtrip mismatch for {name}");
        if prepared.temporary {
            let _ = std::fs::remove_file(&prepared.path);
        }

        // Selecting the image base path (not the manifest) must also work.
        let via_dest = prepare_for_scan(&dest).expect("prepare from image path");
        let got = std::fs::read(&via_dest.path).expect("read prepared image");
        assert_eq!(got, data, "base-path roundtrip mismatch for {name}");
        if via_dest.temporary {
            let _ = std::fs::remove_file(&via_dest.path);
        }

        cleanup(&dir, &manifest);
    }

    #[test]
    fn raw_image_roundtrip() {
        assert_manifest_roundtrip("raw", false, 0);
    }

    #[test]
    fn raw_split_image_roundtrip() {
        assert_manifest_roundtrip("raw-split", false, 1024 * 1024);
    }

    #[test]
    fn compressed_sparse_split_image_roundtrip() {
        assert_manifest_roundtrip("kfi", true, 1024 * 1024);
    }

    #[test]
    fn compressed_image_roundtrip_without_split() {
        assert_manifest_roundtrip("kfi-single", true, 0);
    }

    #[test]
    fn partition_offset_is_copied_from_the_right_place() {
        let (dir, data) = fixture("offset", 3 * 1024 * 1024);
        let source = dir.join("source.bin");
        let dest = dir.join("part.dd");
        let offset = 512 * 1024u64;
        let size = 1024 * 1024u64;
        let opts = ImageOptions {
            source,
            source_offset: offset,
            source_size: size,
            dest,
            part_size: 0,
            compress: false,
            sparse: false,
        };
        let manifest = create_image(&opts, &mut |_, _, _| {}, &|| false).expect("create image");
        let prepared = prepare_for_scan(&manifest).expect("prepare image");
        let got = std::fs::read(&prepared.path).expect("read image");
        assert_eq!(got, &data[offset as usize..(offset + size) as usize]);
        cleanup(&dir, &manifest);
    }

    #[test]
    fn split_part_paths_are_recognized() {
        let (dir, _) = fixture("parts", 2 * 1024 * 1024 + 1);
        let source = dir.join("source.bin");
        let dest = dir.join("image.dd");
        let opts = ImageOptions {
            source,
            source_offset: 0,
            source_size: 2 * 1024 * 1024 + 1,
            dest,
            part_size: 1024 * 1024,
            compress: false,
            sparse: false,
        };
        let manifest = create_image(&opts, &mut |_, _, _| {}, &|| false).expect("create image");
        let second_part = manifest.with_file_name("image.dd.002");
        assert!(second_part.exists());
        assert!(is_image_set_path(&second_part));
        let prepared = prepare_for_scan(&second_part).expect("prepare from second part");
        assert!(prepared.temporary);
        assert_eq!(
            std::fs::metadata(&prepared.path).unwrap().len(),
            2 * 1024 * 1024 + 1
        );
        let _ = std::fs::remove_file(&prepared.path);
        cleanup(&dir, &manifest);
    }
}
