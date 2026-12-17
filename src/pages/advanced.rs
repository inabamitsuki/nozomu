use crate::app::Page;
use crate::theme::{self, Theme};
use crate::widgets::{
    create_primary_button, create_secondary_button, create_title, Header, HEADER_HEIGHT,
};
use crossbeam_channel::Sender;
use fltk::{
    app,
    button::Button,
    enums::{Align, Font, FrameType},
    frame::Frame,
    group::Group,
    input::Input,
    prelude::*,
    text::{TextBuffer, TextDisplay},
    window::Window,
};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

pub struct AdvancedPage;

impl AdvancedPage {
    pub fn new(win_w: i32, win_h: i32, nav_tx: Sender<Page>) -> Self {
        let _theme = Theme::global();
        let mut page = Group::new(0, 0, win_w, win_h, "");

        let header = Rc::new(RefCell::new(Header::new(win_w, nav_tx.clone(), Page::Menu)));

        let title_w = 200;
        let title_h = 40;
        let title = Rc::new(RefCell::new(create_title(
            0,
            0,
            title_w,
            title_h,
            "Advanced Mode",
        )));

        let start_y = HEADER_HEIGHT + 72;
        let btn_w = 250;
        let btn_h = 50;
        let spacing = 20;

        let options: [(&str, fn()); 2] =
            [("Hex Editor", hex_editor), ("Recovery Log", recovery_log)];

        for (i, &(label, handler)) in options.iter().enumerate() {
            let row = i as i32 / 2;
            let col = i as i32 % 2;
            let x = 20 + col * (btn_w + spacing);
            let y = start_y + row * (btn_h + spacing);
            let mut btn = create_primary_button(x, y, btn_w, btn_h, label);
            btn.set_callback(move |_| handler());
        }

        let image_btn = Rc::new(RefCell::new({
            let nav = nav_tx.clone();
            let mut b = create_primary_button(0, 0, btn_w, btn_h, "Recover From Image");
            b.set_callback(move |_| {
                let _ = nav.send(Page::ImageScan);
            });
            b
        }));

        let back_btn = Rc::new(RefCell::new({
            let nav = nav_tx.clone();
            let mut b = create_secondary_button(0, 0, 180, 50, "Back");
            b.set_callback(move |_| {
                let _ = nav.send(Page::Menu);
            });
            b
        }));

        let layout_header = header.clone();
        let rel = (title.clone(), image_btn.clone(), back_btn.clone());
        let relayout = move |w: i32, h: i32| {
            layout_header.borrow_mut().relayout(w);
            rel.0
                .borrow_mut()
                .set_pos((w - title_w) / 2, HEADER_HEIGHT + 12);
            rel.1
                .borrow_mut()
                .set_pos(20, start_y + 2 * (btn_h + spacing));
            rel.2.borrow_mut().set_pos(w - 200, h - 64);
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

fn make_hex_dump(data: &[u8], modified: &[bool], max_bytes: usize) -> String {
    let show = data.len().min(max_bytes);
    if show == 0 {
        return String::from(
            "Offset      00 01 02 03 04 05 06 07  08 09 0A 0B 0C 0D 0E 0F  ASCII\n(empty file)",
        );
    }
    let mut out = String::with_capacity(show * 5);
    out.push_str("Offset      00 01 02 03 04 05 06 07  08 09 0A 0B 0C 0D 0E 0F  ASCII\n");
    for off in (0..show).step_by(16) {
        let end = (off + 16).min(show);
        out.push_str(&format!("{:08X}  ", off));
        for i in off..(off + 16) {
            if i < end {
                if i < modified.len() && modified[i] {
                    out.push_str(&format!("{:02X}*", data[i]));
                } else {
                    out.push_str(&format!("{:02X} ", data[i]));
                }
            } else {
                out.push_str("   ");
            }
            if i == off + 7 {
                out.push(' ');
            }
        }
        out.push(' ');
        for i in off..end {
            let c = data[i];
            out.push(if c.is_ascii_graphic() || c == b' ' {
                c as char
            } else {
                '.'
            });
        }
        out.push('\n');
    }
    if data.len() > max_bytes {
        out.push_str(&format!(
            "... showing {} of {} bytes\n",
            max_bytes,
            data.len()
        ));
    }
    out
}

pub fn hex_editor() {
    let path = match theme::file_chooser("Open File for Hex Editor", "*", ".") {
        Some(p) => p,
        None => return,
    };
    let data = match std::fs::read(&path) {
        Ok(d) => d,
        Err(e) => {
            theme::message("Alert", &format!("Cannot read file: {}", e));
            return;
        }
    };
    let name = Path::new(&path)
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default()
        .to_string();

    struct HexState {
        data: Vec<u8>,
        modified: Vec<bool>,
        path: String,
        dirty: bool,
    }
    let state = Rc::new(RefCell::new(HexState {
        modified: vec![false; data.len()],
        path: path.clone(),
        dirty: false,
        data,
    }));

    const W: i32 = 900;
    const H: i32 = 540;
    let hex_h = H - 140;
    let scr = app::screen_size();
    let wx = ((scr.0 - W as f64) / 2.0) as i32;
    let wy = ((scr.1 - H as f64) / 2.0) as i32;

    let win_holder: Rc<RefCell<Option<Window>>> = Rc::new(RefCell::new(None));
    let win_title = format!("Hex Editor — {}", name);
    let mut win = Window::new(wx.max(0), wy.max(0), W, H, win_title.as_str());
    theme::style_window(&mut win);
    *win_holder.borrow_mut() = Some(win.clone());

    let hex_init = make_hex_dump(&state.borrow().data, &state.borrow().modified, 65536);
    let mut buf = TextBuffer::default();
    buf.set_text(&hex_init);

    let mut display = TextDisplay::new(0, 0, W, hex_h, "");
    theme::style_field(&mut display);
    display.set_buffer(buf.clone());
    display.set_text_font(Font::Courier);
    display.set_text_size(13);
    display.set_frame(FrameType::DownBox);
    win.resizable(&display);

    let st_init = format!(
        "Modified: 0  |  Total: {}",
        fmt_size(state.borrow().data.len() as u64)
    );
    let mut status = Frame::new(10, hex_h + 5, W - 20, 22, st_init.as_str());
    theme::style_label(&mut status);
    status.set_align(Align::Left | Align::Inside);

    let mut offset_label = Frame::new(10, hex_h + 35, 50, 26, "Offset:");
    theme::style_label(&mut offset_label);
    offset_label.set_align(Align::Left | Align::Inside);
    let mut offset_input = Input::new(60, hex_h + 35, 100, 26, "");
    theme::style_input(&mut offset_input);
    offset_input.set_value("0x00000000");

    let mut value_label = Frame::new(175, hex_h + 35, 45, 26, "Value:");
    theme::style_label(&mut value_label);
    value_label.set_align(Align::Left | Align::Inside);
    let mut value_input = Input::new(220, hex_h + 35, 55, 26, "");
    theme::style_input(&mut value_input);

    let mut apply_btn = Button::new(285, hex_h + 35, 70, 26, "Apply");
    theme::style_muted_button(&mut apply_btn);
    let mut revert_btn = Button::new(365, hex_h + 35, 70, 26, "Revert");
    theme::style_muted_button(&mut revert_btn);

    let btn_y = hex_h + 70;
    let mut save_btn = Button::new(10, btn_y, 90, 30, "Save");
    theme::style_button(&mut save_btn);
    let mut save_as_btn = Button::new(110, btn_y, 100, 30, "Save As...");
    theme::style_button(&mut save_as_btn);
    let mut close_btn = Button::new(W - 100, btn_y, 90, 30, "Close");
    theme::style_button(&mut close_btn);

    apply_btn.set_callback({
        let state = state.clone();
        let mut buf = buf.clone();
        let mut status = status.clone();
        let offset_input = offset_input.clone();
        let mut value_input = value_input.clone();
        move |_| {
            let off_str = offset_input.value();
            let val_str = value_input.value();
            let offset = match usize::from_str_radix(off_str.trim_start_matches("0x"), 16) {
                Ok(v) => v,
                Err(_) => {
                    theme::message("Alert", "Invalid offset (must be hex)");
                    return;
                }
            };
            let value = match u8::from_str_radix(val_str.trim_start_matches("0x"), 16) {
                Ok(v) => v,
                Err(_) => {
                    theme::message("Alert", "Invalid value (must be 00-FF)");
                    return;
                }
            };
            {
                let s = state.borrow();
                if offset >= s.data.len() {
                    theme::message("Alert", "Offset exceeds file size");
                    return;
                }
            }
            {
                let mut s = state.borrow_mut();
                s.data[offset] = value;
                s.modified[offset] = true;
                s.dirty = true;
                let mod_count = s.modified.iter().filter(|&&m| m).count();
                status.set_label(&format!(
                    "Modified: {}  |  Total: {}",
                    mod_count,
                    fmt_size(s.data.len() as u64)
                ));
            }
            value_input.set_value("");
            let s = state.borrow();
            buf.set_text(&make_hex_dump(&s.data, &s.modified, 65536));
        }
    });

    revert_btn.set_callback({
        let state = state.clone();
        let mut buf = buf.clone();
        let mut status = status.clone();
        let path = path.clone();
        move |_| {
            let reload = match std::fs::read(&path) {
                Ok(d) => d,
                Err(e) => {
                    theme::message("Alert", &format!("Revert failed: {}", e));
                    return;
                }
            };
            {
                let mut s = state.borrow_mut();
                s.data = reload;
                s.modified.iter_mut().for_each(|m| *m = false);
                s.dirty = false;
                status.set_label(&format!(
                    "Modified: 0  |  Total: {}",
                    fmt_size(s.data.len() as u64)
                ));
            }
            let s = state.borrow();
            buf.set_text(&make_hex_dump(&s.data, &s.modified, 65536));
        }
    });

    save_btn.set_callback({
        let state = state.clone();
        let mut buf = buf.clone();
        let mut status = status.clone();
        move |_| {
            let mut s = state.borrow_mut();
            if std::fs::write(&s.path, &s.data).is_err() {
                theme::message("Alert", "Failed to save file");
                return;
            }
            s.dirty = false;
            s.modified.iter_mut().for_each(|m| *m = false);
            status.set_label(&format!(
                "Modified: 0  |  Total: {}",
                fmt_size(s.data.len() as u64)
            ));
            buf.set_text(&make_hex_dump(&s.data, &s.modified, 65536));
        }
    });

    save_as_btn.set_callback({
        let state = state.clone();
        let mut buf = buf.clone();
        let mut status = status.clone();
        move |_| {
            let new_path = match theme::save_file_chooser("Save Hex Editor Output As", "*", "", ".")
            {
                Some(p) => p,
                None => return,
            };
            {
                let s = state.borrow();
                if std::fs::write(&new_path, &s.data).is_err() {
                    theme::message("Alert", "Failed to write file");
                    return;
                }
            }
            let mut s = state.borrow_mut();
            s.path = new_path;
            s.dirty = false;
            s.modified.iter_mut().for_each(|m| *m = false);
            status.set_label(&format!(
                "Modified: 0  |  Total: {}",
                fmt_size(s.data.len() as u64)
            ));
            buf.set_text(&make_hex_dump(&s.data, &s.modified, 65536));
        }
    });

    close_btn.set_callback({
        let win_holder = win_holder.clone();
        let state = state.clone();
        let mut buf = buf.clone();
        let mut status = status.clone();
        move |_| {
            if state.borrow().dirty {
                let ret = theme::choice(
                    "Unsaved Changes",
                    "You have unsaved changes.\nSave before closing?",
                    &["Save", "Discard", "Cancel"],
                );
                match ret {
                    Some(0) => {
                        let mut s = state.borrow_mut();
                        let _ = std::fs::write(&s.path, &s.data);
                        s.dirty = false;
                        s.modified.iter_mut().for_each(|m| *m = false);
                        status.set_label(&format!(
                            "Modified: 0  |  Total: {}",
                            fmt_size(s.data.len() as u64)
                        ));
                        buf.set_text(&make_hex_dump(&s.data, &s.modified, 65536));
                    }
                    Some(1) => {}
                    _ => return,
                }
            }
            if let Some(mut w) = win_holder.borrow_mut().take() {
                w.hide();
            }
        }
    });

    win.set_callback({
        let win_holder = win_holder.clone();
        let state = state.clone();
        let mut buf = buf.clone();
        let mut status = status.clone();
        move |w| {
            if state.borrow().dirty {
                let ret = theme::choice(
                    "Unsaved Changes",
                    "You have unsaved changes.\nSave before closing?",
                    &["Save", "Discard", "Cancel"],
                );
                match ret {
                    Some(0) => {
                        let mut s = state.borrow_mut();
                        let _ = std::fs::write(&s.path, &s.data);
                        s.dirty = false;
                        s.modified.iter_mut().for_each(|m| *m = false);
                        status.set_label(&format!(
                            "Modified: 0  |  Total: {}",
                            fmt_size(s.data.len() as u64)
                        ));
                        buf.set_text(&make_hex_dump(&s.data, &s.modified, 65536));
                    }
                    Some(1) => {}
                    _ => return,
                }
            }
            w.hide();
            *win_holder.borrow_mut() = None;
        }
    });

    win.end();
    win.show();

    // Leak the local handle so the window stays alive after the function returns.
    std::mem::forget(win);
}

pub fn recovery_log() {
    let candidates = ["/tmp/recovery_log.txt", "/tmp/nozomu_recovery.log"];
    let mut content = String::new();
    for path in &candidates {
        if Path::new(path).exists() {
            match std::fs::read_to_string(path) {
                Ok(s) => {
                    content = s;
                    break;
                }
                Err(_) => continue,
            }
        }
    }
    if content.is_empty() {
        if let Ok(entries) = std::fs::read_dir("/tmp") {
            let mut logs: Vec<String> = Vec::new();
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.contains("recovery") || name.contains("photorec") || name.contains("nozomu")
                {
                    if let Ok(m) = entry.metadata() {
                        if m.is_file() && m.len() < 1_000_000 {
                            if let Ok(d) = std::fs::read_to_string(entry.path()) {
                                logs.push(format!("── {} ──\n{}", name, d));
                            }
                        }
                    }
                }
            }
            if !logs.is_empty() {
                content = logs.join("\n");
            }
        }
    }
    if content.is_empty() {
        theme::message("Recovery Log", "No recovery log files found.\n\nRecovery logs are created during the scan process and saved to the temporary or output directory.");
    } else {
        let truncated = if content.len() > 5000 {
            let t = content[..5000].to_string();
            t + "\n\n... (truncated)"
        } else {
            content
        };
        theme::message("Recovery Log", &truncated);
    }
}

fn fmt_size(s: u64) -> String {
    if s >= 1_000_000_000 {
        format!("{:.2} GB", s as f64 / 1_000_000_000.0)
    } else if s >= 1_000_000 {
        format!("{:.2} MB", s as f64 / 1_000_000.0)
    } else if s >= 1024 {
        format!("{:.1} KB", s as f64 / 1024.0)
    } else {
        format!("{} B", s)
    }
}
