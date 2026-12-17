use crate::backend::image::{self, ImageOptions};
use crate::backend::photorec::{PhotoRecController, PhotoRecOptions};
use crate::backend::recovery;
use crossbeam_channel::{unbounded, Receiver, Sender};
use std::thread;
use std::time::Duration;

pub struct Worker {
    pub sender: Sender<WorkerCommand>,
    receiver: Receiver<WorkerEvent>,
}

impl Worker {
    pub fn new() -> Self {
        let (cmd_sender, cmd_receiver) = unbounded();
        let (event_sender, event_receiver) = unbounded();

        thread::spawn(move || {
            Self::worker_thread(cmd_receiver, event_sender);
        });

        Self {
            sender: cmd_sender,
            receiver: event_receiver,
        }
    }

    pub fn event_receiver(&self) -> Receiver<WorkerEvent> {
        self.receiver.clone()
    }

    fn worker_thread(receiver: Receiver<WorkerCommand>, event_sender: Sender<WorkerEvent>) {
        let controller = match PhotoRecController::new() {
            Ok(c) => Some(c),
            Err(e) => {
                let _ = event_sender.send(WorkerEvent::LogMessage(format!(
                    "PhotoRec carve engine unavailable: {}",
                    e
                )));
                None
            }
        };

        let _ = event_sender.send(WorkerEvent::Ready);

        loop {
            match receiver.recv() {
                Ok(command) => match command {
                    WorkerCommand::StartImageRecovery { image, output_dir } => {
                        let _ = event_sender.send(WorkerEvent::ScanStarted {
                            output_dir: output_dir.clone(),
                        });
                        let image_path = std::path::Path::new(&image);
                        let prepared = match image::prepare_for_scan(image_path) {
                            Ok(p) => p,
                            Err(e) => {
                                let _ = event_sender.send(WorkerEvent::FatalError(e));
                                continue;
                            }
                        };
                        let scan_path = prepared.path.clone();
                        let _temp_image = TempImageGuard(if prepared.temporary {
                            Some(prepared.path)
                        } else {
                            None
                        });
                        let was_stopped = std::cell::Cell::new(false);
                        let mut is_stopped = || {
                            if matches!(receiver.try_recv(), Ok(WorkerCommand::StopScan)) {
                                was_stopped.set(true);
                                true
                            } else {
                                false
                            }
                        };
                        match recovery::recover_image(
                            &scan_path,
                            std::path::Path::new(&output_dir),
                            &event_sender,
                            &mut is_stopped,
                        ) {
                            Ok(report) => {
                                let _ = event_sender.send(WorkerEvent::LogMessage(format!(
                                    "Native {} recovery: {} files -> {} (filesystem offset {})",
                                    report.filesystem.name(),
                                    report.files,
                                    report.out_root.display(),
                                    report.offset
                                )));
                                if was_stopped.get() {
                                    let _ = event_sender.send(WorkerEvent::ScanStopped);
                                } else {
                                    let _ = event_sender.send(WorkerEvent::ScanComplete);
                                }
                            }
                            Err(e) => {
                                let _ = event_sender.send(WorkerEvent::FatalError(e));
                            }
                        }
                    }
                    WorkerCommand::StartScan {
                        device,
                        output_dir,
                        options,
                        part_offset,
                        part_size,
                        dd_path,
                        dd_compress,
                        dd_split,
                        scan_type,
                    } => {
                        let mut scan_part_size = part_size;
                        if scan_type == "Quick"
                            && (scan_part_size == 0 || scan_part_size > 100_000_000)
                        {
                            scan_part_size = 100_000_000;
                        }

                        let mut scan_device = device.clone();
                        let mut scan_part_offset = part_offset;
                        let mut scan_part_size_final = scan_part_size;
                        let mut temp_image: Option<std::path::PathBuf> = None;

                        if let Some(ref dd_path) = dd_path {
                            if dd_path.trim().is_empty() {
                                let _ = event_sender.send(WorkerEvent::Error(
                                    "Cannot create image: image path is empty".to_string(),
                                ));
                                continue;
                            }
                            let _ = event_sender.send(WorkerEvent::ScanStarted {
                                output_dir: output_dir.clone(),
                            });
                            if part_size == 0 {
                                let _ = event_sender.send(WorkerEvent::Error(
                                    "Cannot create image: partition size is unknown".to_string(),
                                ));
                                continue;
                            }
                            let opts = ImageOptions {
                                source: std::path::PathBuf::from(&device),
                                source_offset: part_offset,
                                source_size: part_size,
                                dest: std::path::PathBuf::from(dd_path),
                                part_size: dd_split,
                                compress: dd_compress,
                                sparse: dd_compress,
                            };
                            let mut on_progress = |copied: u64, total: u64, errors: u64| {
                                let pct = if total > 0 {
                                    ((copied.saturating_mul(100)) / total).min(99) as u32
                                } else {
                                    0
                                };
                                let _ = event_sender.send(WorkerEvent::ProgressUpdate {
                                    percent: pct,
                                    current_file: format!(
                                        "Creating image: {} — {} of {} ({}%), {} unreadable sector(s)",
                                        dd_path,
                                        fmt_bytes(copied),
                                        fmt_bytes(total),
                                        pct,
                                        errors
                                    ),
                                    files_found: 0,
                                });
                            };
                            let stopped =
                                || matches!(receiver.try_recv(), Ok(WorkerCommand::StopScan));
                            let manifest =
                                match image::create_image(&opts, &mut on_progress, &stopped) {
                                    Ok(path) => path,
                                    Err(e) => {
                                        let _ = event_sender.send(WorkerEvent::Error(e));
                                        continue;
                                    }
                                };
                            let prepared = match image::prepare_for_scan(&manifest) {
                                Ok(p) => p,
                                Err(e) => {
                                    let _ = event_sender.send(WorkerEvent::Error(e));
                                    continue;
                                }
                            };
                            scan_device = prepared.path.to_string_lossy().into_owned();
                            if prepared.temporary {
                                temp_image = Some(prepared.path);
                            }
                            // The image covers exactly the selected partition and
                            // starts at byte 0, so the scan offset resets.
                            scan_part_offset = 0;
                            scan_part_size_final = scan_part_size;
                            let _ = event_sender.send(WorkerEvent::ProgressUpdate {
                                percent: 100,
                                current_file: format!("Image ready: {}", manifest.display()),
                                files_found: 0,
                            });
                        } else {
                            // A manifest or split part gets materialized to a
                            // temporary raw file; plain devices/images pass through.
                            let device_path = std::path::Path::new(&device);
                            let looks_like_image_set = image::is_image_set_path(device_path);
                            match image::prepare_for_scan(device_path) {
                                Ok(prepared) => {
                                    scan_device = prepared.path.to_string_lossy().into_owned();
                                    if prepared.temporary {
                                        temp_image = Some(prepared.path);
                                    }
                                }
                                Err(e) => {
                                    if looks_like_image_set {
                                        let _ = event_sender.send(WorkerEvent::Error(e));
                                        continue;
                                    }
                                }
                            }
                        }
                        let _temp_image = TempImageGuard(temp_image);

                        if let Some(ref ctrl) = controller {
                            match ctrl.start_scan(
                                &scan_device,
                                &output_dir,
                                &options,
                                event_sender.clone(),
                                scan_part_offset,
                                scan_part_size_final,
                            ) {
                                Ok(_) => {
                                    let _ = event_sender.send(WorkerEvent::ScanStarted {
                                        output_dir: output_dir.clone(),
                                    });
                                    let mut stopped = false;
                                    loop {
                                        if let Ok(WorkerCommand::StopScan) = receiver.try_recv() {
                                            let _ = ctrl.stop();
                                            stopped = true;
                                        }
                                        if !ctrl.is_running() {
                                            break;
                                        }
                                        thread::sleep(Duration::from_millis(200));
                                    }
                                    // Wait for the C scan thread to fully exit before freeing the
                                    // callback sender it still holds (prevents use-after-free).
                                    while ctrl.is_running() {
                                        thread::sleep(Duration::from_millis(100));
                                    }
                                    ctrl.reclaim_callbacks();
                                    if stopped {
                                        let _ = event_sender.send(WorkerEvent::ScanStopped);
                                    } else {
                                        let _ = event_sender.send(WorkerEvent::ScanComplete);
                                    }
                                }
                                Err(e) => {
                                    let _ = event_sender.send(WorkerEvent::Error(e));
                                }
                            }
                        } else {
                            let _ = event_sender
                                .send(WorkerEvent::Error("Controller not available".to_string()));
                        }
                    }
                    WorkerCommand::StopScan => {
                        if let Some(ref ctrl) = controller {
                            let _ = ctrl.stop();
                            let _ = event_sender.send(WorkerEvent::ScanStopped);
                        }
                    }
                },
                Err(_) => break,
            }
        }
    }
}

impl Default for Worker {
    fn default() -> Self {
        Self::new()
    }
}

/// Removes a temporary raw image when the scan finishes, fails or is cancelled.
struct TempImageGuard(Option<std::path::PathBuf>);

impl Drop for TempImageGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[derive(Debug, Clone)]
pub enum WorkerCommand {
    StartImageRecovery {
        image: String,
        output_dir: String,
    },
    StartScan {
        device: String,
        output_dir: String,
        options: PhotoRecOptions,
        part_offset: u64,
        part_size: u64,
        dd_path: Option<String>,
        dd_compress: bool,
        dd_split: u64,
        scan_type: String,
    },
    StopScan,
}

fn fmt_bytes(s: u64) -> String {
    if s >= 1_000_000_000 {
        format!("{:.1} GB", s as f64 / 1_000_000_000.0)
    } else if s >= 1_000_000 {
        format!("{:.1} MB", s as f64 / 1_000_000.0)
    } else if s >= 1024 {
        format!("{:.1} KB", s as f64 / 1024.0)
    } else {
        format!("{} B", s)
    }
}

#[derive(Debug, Clone)]
pub enum WorkerEvent {
    Ready,
    ScanStarted {
        output_dir: String,
    },
    ProgressUpdate {
        percent: u32,
        current_file: String,
        files_found: u64,
    },
    FileFound {
        filename: String,
        extension: String,
        size: u64,
    },
    LogMessage(String),
    ScanComplete,
    ScanStopped,
    FatalError(String),
    Error(String),
}
