use crate::app::Page;
use crate::backend::recovery::{detect_filesystem, Filesystem};
use crate::theme::Theme;
use crate::util::disks::{enumerate_disks, enumerate_partitions, format_capacity, DiskInfo};
use crate::widgets::{create_secondary_button, set_icon, Header, HEADER_HEIGHT};
use crossbeam_channel::Sender;
use fltk::{
    button::Button,
    enums::{Align, FrameType},
    frame::Frame,
    group::Group,
    prelude::*,
};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

pub struct MenuPage;

impl MenuPage {
    pub fn new(
        win_w: i32,
        win_h: i32,
        nav_tx: Sender<Page>,
        selected_device: Rc<RefCell<Option<String>>>,
    ) -> Self {
        let theme = Theme::global();
        let disks = enumerate_disks();
        let internal: Vec<DiskInfo> = disks.iter().filter(|d| !d.removable).cloned().collect();
        let removable: Vec<DiskInfo> = disks.iter().filter(|d| d.removable).cloned().collect();

        let mut page = Group::new(0, 0, win_w, win_h, "");

        let header = Rc::new(RefCell::new(Header::new(win_w, nav_tx.clone(), Page::Scan)));

        let margin = 40;
        let gap = 24;
        let card_h = 140;
        let initial_card_w = ((win_w - margin * 2 - gap) / 2).max(320);

        let computer_icon = Rc::new(RefCell::new(Frame::new(0, 0, 64, 64, "")));
        {
            let mut f = computer_icon.borrow_mut();
            f.set_frame(FrameType::NoBox);
            set_icon(&mut *f, "pc", 56);
        }

        let computer_title = Rc::new(RefCell::new(Frame::new(
            0,
            0,
            0,
            64,
            format!(
                "This Computer : {} storage device",
                internal.len() + removable.len()
            )
            .as_str(),
        )));
        {
            let mut f = computer_title.borrow_mut();
            f.set_label_color(theme.text);
            f.set_label_size(theme.font_size + 12);
            f.set_label_font(fltk::enums::Font::HelveticaBold);
            f.set_align(Align::Left | Align::Inside);
            f.set_frame(FrameType::NoBox);
        }

        let storage_label = Rc::new(RefCell::new(Frame::new(0, 0, 0, 28, "storage device")));
        {
            let mut f = storage_label.borrow_mut();
            f.set_label_color(theme.text);
            f.set_label_size(theme.font_size + 4);
            f.set_align(Align::Left | Align::Inside);
            f.set_frame(FrameType::NoBox);
        }

        let removable_label = Rc::new(RefCell::new(Frame::new(
            0,
            0,
            0,
            28,
            "Removable storage device",
        )));
        {
            let mut f = removable_label.borrow_mut();
            f.set_label_color(theme.text);
            f.set_label_size(theme.font_size + 4);
            f.set_align(Align::Left | Align::Inside);
            f.set_frame(FrameType::NoBox);
        }

        let empty_label = Rc::new(RefCell::new(Frame::new(
            0,
            0,
            0,
            28,
            "No storage devices detected. Run with root privileges if devices are missing.",
        )));
        {
            let mut f = empty_label.borrow_mut();
            f.set_label_color(theme.muted);
            f.set_label_size(theme.font_size);
            f.set_align(Align::Left | Align::Inside);
            f.set_frame(FrameType::NoBox);
        }

        let mut internal_cards = Vec::new();
        for disk in &internal {
            let partitions = enumerate_partitions(&disk.device).len();
            let nav = nav_tx.clone();
            let selected = selected_device.clone();
            let device = disk.device.clone();
            let card = create_device_card(
                disk,
                partitions,
                "disk",
                initial_card_w,
                card_h,
                move || {
                    *selected.borrow_mut() = Some(device.clone());
                    let _ = nav.send(Page::Scan);
                },
            );
            internal_cards.push(card);
        }

        let mut removable_cards = Vec::new();
        for disk in &removable {
            let partitions = enumerate_partitions(&disk.device).len();
            let nav = nav_tx.clone();
            let selected = selected_device.clone();
            let device = disk.device.clone();
            let card = create_device_card(
                disk,
                partitions,
                removable_icon(disk),
                initial_card_w,
                card_h,
                move || {
                    *selected.borrow_mut() = Some(device.clone());
                    let _ = nav.send(Page::Scan);
                },
            );
            removable_cards.push(card);
        }

        if internal.is_empty() {
            storage_label.borrow_mut().hide();
        }
        if removable.is_empty() {
            removable_label.borrow_mut().hide();
        }
        if !disks.is_empty() {
            empty_label.borrow_mut().hide();
        }

        let advanced_btn = Rc::new(RefCell::new(create_secondary_button(
            0, 0, 120, 38, "Advanced",
        )));
        let settings_btn = Rc::new(RefCell::new(create_secondary_button(
            0, 0, 120, 38, "Settings",
        )));
        let exit_btn = Rc::new(RefCell::new(create_secondary_button(0, 0, 100, 38, "Exit")));

        {
            let nav = nav_tx.clone();
            advanced_btn.borrow_mut().set_callback(move |_| {
                let _ = nav.send(Page::Advanced);
            });
        }
        {
            let nav = nav_tx.clone();
            settings_btn.borrow_mut().set_callback(move |_| {
                let _ = nav.send(Page::Settings);
            });
        }
        exit_btn.borrow_mut().set_callback(|_| {
            std::process::exit(0);
        });

        let version = Rc::new(RefCell::new(Frame::new(
            0,
            0,
            260,
            26,
            format!("nozomu {}", crate::util::APP_VERSION).as_str(),
        )));
        {
            let mut v = version.borrow_mut();
            v.set_label_color(theme.muted);
            v.set_label_size(theme.font_size - 1);
            v.set_align(Align::Left | Align::Inside);
            v.set_frame(FrameType::NoBox);
        }

        let layout_header = header.clone();
        let layout_icon = computer_icon.clone();
        let layout_title = computer_title.clone();
        let layout_storage = storage_label.clone();
        let layout_removable = removable_label.clone();
        let layout_empty = empty_label.clone();
        let layout_advanced = advanced_btn.clone();
        let layout_settings = settings_btn.clone();
        let layout_exit = exit_btn.clone();
        let layout_version = version.clone();
        let internal_rows = internal_cards;
        let removable_rows = removable_cards;

        let relayout = move |w: i32, h: i32| {
            layout_header.borrow_mut().relayout(w);

            let cols = if w >= 1000 { 2 } else { 1 };
            let card_w = if cols == 2 {
                ((w - margin * 2 - gap) / 2).clamp(320, 560)
            } else {
                (w - margin * 2).clamp(320, 640)
            };
            let left = (w - (card_w * cols + gap * (cols - 1))) / 2;
            let heading_y = HEADER_HEIGHT + 16;
            layout_icon.borrow_mut().set_pos(left, heading_y);
            layout_title.borrow_mut().set_pos(left + 72, heading_y);
            layout_title
                .borrow_mut()
                .set_size((w - left - 72 - margin).max(200), 64);

            let section_y = HEADER_HEIGHT + 92;
            layout_storage.borrow_mut().set_pos(left, section_y);
            layout_storage
                .borrow_mut()
                .set_size((w - left - margin).max(200), 28);

            let cards_y = HEADER_HEIGHT + 126;
            for (i, card) in internal_rows.iter().enumerate() {
                let col = (i % cols as usize) as i32;
                let row = (i / cols as usize) as i32;
                card.layout(
                    left + col * (card_w + gap),
                    cards_y + row * (card_h + gap),
                    card_w,
                    card_h,
                );
            }

            let rows = (internal_rows.len() as i32 + cols - 1) / cols;
            let internal_bottom = if rows == 0 {
                cards_y
            } else {
                cards_y + rows * card_h + (rows - 1) * gap
            };
            let removable_y = internal_bottom + 22;
            layout_removable.borrow_mut().set_pos(left, removable_y);
            layout_removable
                .borrow_mut()
                .set_size((w - left - margin).max(200), 28);
            for (i, card) in removable_rows.iter().enumerate() {
                let col = (i % cols as usize) as i32;
                let row = (i / cols as usize) as i32;
                card.layout(
                    left + col * (card_w + gap),
                    removable_y + 34 + row * (card_h + gap),
                    card_w,
                    card_h,
                );
            }

            let empty_y = if internal_rows.is_empty() && removable_rows.is_empty() {
                cards_y
            } else {
                removable_y
            };
            layout_empty.borrow_mut().set_pos(left, empty_y);
            layout_empty
                .borrow_mut()
                .set_size((w - left - margin).max(200), 28);

            let action_y = h - 52;
            let exit_x = w - margin - 100;
            let settings_x = exit_x - 12 - 120;
            let advanced_x = settings_x - 12 - 120;
            layout_advanced.borrow_mut().set_pos(advanced_x, action_y);
            layout_settings.borrow_mut().set_pos(settings_x, action_y);
            layout_exit.borrow_mut().set_pos(exit_x, action_y);
            layout_version.borrow_mut().set_pos(margin, h - 36);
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

struct DeviceCard {
    background: Rc<RefCell<Frame>>,
    icon: Rc<RefCell<Frame>>,
    lines: Vec<Rc<RefCell<Frame>>>,
    overlay: Rc<RefCell<Button>>,
}

impl DeviceCard {
    fn layout(&self, x: i32, y: i32, width: i32, height: i32) {
        self.background.borrow_mut().set_pos(x, y);
        self.background.borrow_mut().set_size(width, height);

        let icon_size = 90;
        self.icon
            .borrow_mut()
            .set_pos(x + 16, y + (height - icon_size) / 2);
        self.icon.borrow_mut().set_size(icon_size, icon_size);

        let text_x = 118;
        let text_w = (width - text_x - 20).max(100);
        for (i, line) in self.lines.iter().enumerate() {
            line.borrow_mut()
                .set_pos(x + text_x, y + 12 + i as i32 * 30);
            line.borrow_mut().set_size(text_w, 26);
        }

        self.overlay.borrow_mut().set_pos(x, y);
        self.overlay.borrow_mut().set_size(width, height);
    }
}

fn create_device_card(
    disk: &DiskInfo,
    partitions: usize,
    icon_name: &str,
    width: i32,
    height: i32,
    on_click: impl Fn() + 'static,
) -> DeviceCard {
    let theme = Theme::global();

    let mut background = Frame::new(0, 0, width, height, "");
    background.set_frame(FrameType::RoundedBox);
    background.set_color(theme.secondary);

    let icon_size = 90;
    let mut icon = Frame::new(16, (height - icon_size) / 2, icon_size, icon_size, "");
    icon.set_frame(FrameType::NoBox);
    set_icon(&mut icon, icon_name, icon_size);

    let name = disk.device.strip_prefix("/dev/").unwrap_or(&disk.device);
    let model = if disk.model.trim().is_empty() {
        name
    } else {
        disk.model.trim()
    };
    let model = fit(model, 38);
    let lines = [
        format!("Device : {}", model),
        format!("Name : {}", name),
        format!("Size : {}", format_capacity(disk.capacity)),
        format!("Partitions : {}", partitions),
    ];

    let text_x = 118;
    let text_w = (width - text_x - 20).max(100);
    let mut line_frames = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let mut f = Frame::new(text_x, 12 + i as i32 * 30, text_w, 26, line.as_str());
        f.set_label_color(theme.text);
        f.set_label_size(theme.font_size + 1);
        f.set_align(Align::Left | Align::Inside);
        f.set_frame(FrameType::NoBox);
        line_frames.push(Rc::new(RefCell::new(f)));
    }

    let mut overlay = Button::new(0, 0, width, height, "");
    overlay.set_frame(FrameType::NoBox);
    overlay.set_color(theme.secondary);
    overlay.clear_visible_focus();
    overlay.set_callback(move |_| on_click());

    DeviceCard {
        background: Rc::new(RefCell::new(background)),
        icon: Rc::new(RefCell::new(icon)),
        lines: line_frames,
        overlay: Rc::new(RefCell::new(overlay)),
    }
}

fn removable_icon(disk: &DiskInfo) -> &'static str {
    let fs = enumerate_partitions(&disk.device)
        .first()
        .and_then(|p| detect_filesystem(Path::new(&p.device)).ok())
        .or_else(|| detect_filesystem(Path::new(&disk.device)).ok());

    match fs {
        Some(Filesystem::Ntfs) => "usb_ntfs",
        Some(Filesystem::Fat) => "usb_fat",
        Some(Filesystem::ExFat) => "usb_exfat",
        Some(Filesystem::Ext) => "usb_ext",
        _ => "disk",
    }
}

fn fit(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}
