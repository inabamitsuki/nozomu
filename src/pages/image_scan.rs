use crate::app::Page;
use crate::backend::{PhotoRecOptions, WorkerCommand};
use crate::theme::{self, Theme};
use crate::util::config::Config;
use crate::widgets::{create_primary_button, create_secondary_button, create_title, Header};
use crossbeam_channel::Sender;
use fltk::{button::CheckButton, frame::Frame, group::Group, prelude::*};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

pub struct ImageScanPage;

impl ImageScanPage {
    pub fn new(
        win_w: i32,
        win_h: i32,
        nav_tx: Sender<Page>,
        cmd_tx: Sender<WorkerCommand>,
    ) -> Self {
        let theme = Theme::global();
        let config = Config::load(&Config::default_path()).unwrap_or_default();
        let default_dir = config.default_recovery_folder.clone();

        let mut page = Group::new(0, 0, win_w, win_h, "");

        let header = Rc::new(RefCell::new(Header::new(
            win_w,
            nav_tx.clone(),
            Page::ImageScan,
        )));

        let title_w = 300;
        let title_h = 40;
        let title = Rc::new(RefCell::new(create_title(
            0,
            0,
            title_w,
            title_h,
            "Recover From Image",
        )));
        title.borrow_mut().hide();

        let label_w = 120;
        let field_w = 400;
        let field_h = 35;
        let spacing = 50;
        let start_y = 100;
        let anchor_x = 20;

        let mut image_label = Frame::new(anchor_x, start_y, label_w, field_h, "Image File:");
        image_label.set_label_color(theme.text);
        image_label.set_label_size(theme.font_size);

        let img_input = Rc::new(RefCell::new({
            let mut i = fltk::input::Input::new(anchor_x + label_w, start_y, field_w, field_h, "");
            i.set_color(theme.field);
            i.set_text_color(theme.text);
            i.set_selection_color(theme.primary);
            i.set_readonly(true);
            i
        }));

        let browse_btn = Rc::new(RefCell::new({
            let mut b = fltk::button::Button::new(
                anchor_x + label_w + field_w + 10,
                start_y,
                100,
                field_h,
                "Browse",
            );
            b.set_color(theme.primary);
            b.set_label_color(theme.text);
            b.set_label_size(theme.font_size);
            b
        }));

        let info_y = start_y + spacing;
        let info_label = Rc::new(RefCell::new(Frame::new(
            anchor_x,
            info_y,
            500,
            25,
            "No image selected — native NTFS recovery",
        )));
        {
            let mut f = info_label.borrow_mut();
            f.set_label_color(theme.text);
            f.set_label_size(theme.font_size - 2);
        }

        let mut dest_label =
            Frame::new(anchor_x, info_y + spacing, label_w, field_h, "Destination:");
        dest_label.set_label_color(theme.text);
        dest_label.set_label_size(theme.font_size);

        let dest_input = Rc::new(RefCell::new({
            let mut i = fltk::input::Input::new(
                anchor_x + label_w,
                info_y + spacing,
                field_w - 110,
                field_h,
                "",
            );
            i.set_value(&default_dir);
            i.set_color(theme.field);
            i.set_text_color(theme.text);
            i
        }));

        let _dest_browse = Rc::new(RefCell::new({
            let dest_input = dest_input.clone();
            let mut b = fltk::button::Button::new(
                anchor_x + label_w + field_w - 110 + 10,
                info_y + spacing,
                100,
                field_h,
                "Browse",
            );
            b.set_color(theme.primary);
            b.set_label_color(theme.text);
            b.set_label_size(theme.font_size);
            b.set_callback(move |_| {
                if let Some(dir) = theme::dir_chooser("Select Destination Directory", "/tmp") {
                    dest_input.borrow_mut().set_value(&dir);
                }
            });
            b
        }));

        let carve_y = info_y + spacing * 2;
        let carve_check = Rc::new(RefCell::new({
            let mut c = CheckButton::new(
                anchor_x,
                carve_y,
                430,
                28,
                "Carve with PhotoRec (any filesystem)",
            );
            c.set_label_color(theme.text);
            c.set_label_size(theme.font_size - 1);
            c.set_color(theme.text);
            c.set_value(false);
            c.set_tooltip(
                "Use the PhotoRec carve engine instead of the native filesystem\n\
                 pass. Needed for FAT, exFAT, ext, and other non-NTFS images.",
            );
            c
        }));

        let mode_hint = Rc::new(RefCell::new(Frame::new(
            anchor_x,
            carve_y + 35,
            win_w - anchor_x * 2,
            25,
            "Native mode recovers NTFS files with exact names and folders.",
        )));
        {
            let mut f = mode_hint.borrow_mut();
            f.set_label_color(theme.muted);
            f.set_label_size(theme.font_size - 2);
        }
        {
            let hint = mode_hint.clone();
            carve_check.borrow_mut().set_callback(move |c| {
                hint.borrow_mut().set_label(if c.is_checked() {
                    "Carve mode ignores filesystem structure and recovers files by type."
                } else {
                    "Native mode recovers NTFS files with exact names and folders."
                });
            });
        }

        let path = Rc::new(RefCell::new(String::new()));
        let path_browse = path.clone();
        let info_txt = info_label.clone();
        let img_input_browse = img_input.clone();

        browse_btn.borrow_mut().set_callback(move |_| {
            if let Some(fname) = theme::file_chooser(
                "Select Disk Image",
                "*.{dd,img,iso,raw,bin,dmg,kfi,json,001,002}",
                ".",
            ) {
                *path_browse.borrow_mut() = fname.clone();
                img_input_browse.borrow_mut().set_value(&fname);

                let meta = std::fs::metadata(&fname);
                let size_str = match meta {
                    Ok(m) => {
                        let s = m.len();
                        if s > 1_000_000_000 {
                            format!("{:.2} GB", s as f64 / 1_000_000_000.0)
                        } else if s > 1_000_000 {
                            format!("{:.2} MB", s as f64 / 1_000_000.0)
                        } else {
                            format!("{} bytes", s)
                        }
                    }
                    Err(_) => "unknown size".to_string(),
                };
                let name = Path::new(&fname)
                    .file_name()
                    .map(|n| n.to_string_lossy())
                    .unwrap_or_default();
                let fs_hint = if crate::backend::image::is_image_set_path(Path::new(&fname)) {
                    "Nozomu image".to_string()
                } else {
                    match crate::backend::recovery::detect_filesystem(Path::new(&fname)) {
                        Ok(crate::backend::recovery::Filesystem::Ntfs) => {
                            "NTFS — native recovery".to_string()
                        }
                        Ok(crate::backend::recovery::Filesystem::Unknown) => {
                            "native checks NTFS".to_string()
                        }
                        Ok(fs) => format!("{} — enable PhotoRec carving", fs.name()),
                        Err(_) => "unknown filesystem".to_string(),
                    }
                };
                info_txt
                    .borrow_mut()
                    .set_label(&format!("{}  ({}) — {}", name, size_str, fs_hint));
            }
        });

        let back_btn = Rc::new(RefCell::new({
            let nav = nav_tx.clone();
            let mut b = create_secondary_button(0, 0, 150, 50, "Back");
            b.set_callback(move |_| {
                let _ = nav.send(Page::Menu);
            });
            b
        }));

        let start_btn = Rc::new(RefCell::new({
            let path_start = path.clone();
            let dest_input_start = dest_input.clone();
            let carve_start = carve_check.clone();
            let tx = cmd_tx.clone();
            let default_dir = default_dir.clone();
            let mut b = create_primary_button(0, 0, 180, 50, "Start Recovery");
            b.set_callback(move |_| {
                let dev = path_start.borrow().clone();
                if dev.is_empty() {
                    return;
                }
                let out = dest_input_start.borrow().value();
                let out_dir = if out.is_empty() {
                    default_dir.clone()
                } else {
                    out
                };
                let cmd = if carve_start.borrow().is_checked() {
                    WorkerCommand::StartScan {
                        device: dev,
                        output_dir: out_dir,
                        options: PhotoRecOptions::default(),
                        part_offset: 0,
                        part_size: 0,
                        dd_path: None,
                        dd_compress: false,
                        dd_split: 0,
                        scan_type: "Deep".to_string(),
                    }
                } else {
                    WorkerCommand::StartImageRecovery {
                        image: dev,
                        output_dir: out_dir,
                    }
                };
                let _ = tx.send(cmd);
            });
            b
        }));

        let rel = (
            title.clone(),
            back_btn.clone(),
            start_btn.clone(),
            mode_hint.clone(),
            info_label.clone(),
        );
        let layout_header = header.clone();
        let relayout = move |w: i32, h: i32| {
            layout_header.borrow_mut().relayout(w);
            rel.0.borrow_mut().set_pos((w - title_w) / 2, 20);
            rel.1.borrow_mut().set_pos(20, h - 80);
            rel.2.borrow_mut().set_pos(w - 200, h - 80);
            rel.3.borrow_mut().resize(20, carve_y + 35, w - 40, 25);
            rel.4.borrow_mut().resize(20, info_y, w - 40, 25);
        };

        relayout(win_w, win_h);
        page.resize_callback(move |_, _, _, w, h| relayout(w, h));

        let spacer = fltk::frame::Frame::new(0, 0, 0, 0, "");
        page.resizable(&spacer);
        page.end();
        page.show();

        Self
    }
}
