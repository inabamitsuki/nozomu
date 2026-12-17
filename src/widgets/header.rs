use crate::app::Page;
use crate::theme::Theme;
use crate::widgets::icons::set_icon;
use crossbeam_channel::Sender;
use fltk::{
    button::Button,
    enums::{Align, Color, Font, FrameType},
    frame::Frame,
    group::Group,
    prelude::*,
};

pub const HEADER_HEIGHT: i32 = 72;

/// Branded top bar with the two recovery modes, matching the design mockup.
pub struct Header {
    group: Group,
    logo: Frame,
    separator: Frame,
    hardware: Group,
    image: Group,
}

impl Header {
    pub fn new(width: i32, nav_tx: Sender<Page>, active: Page) -> Self {
        let theme = Theme::global();

        let mut group = Group::new(0, 0, width, HEADER_HEIGHT, "");
        group.set_color(theme.header);
        group.set_frame(FrameType::FlatBox);

        let mut logo = Frame::new(24, 0, 180, HEADER_HEIGHT, "nozomu");
        logo.set_label_color(theme.text);
        logo.set_label_size(30);
        logo.set_label_font(Font::HelveticaBold);
        logo.set_align(Align::Left | Align::Inside);
        logo.set_frame(FrameType::NoBox);

        let mut separator = Frame::new(204, 18, 2, HEADER_HEIGHT - 36, "");
        separator.set_frame(FrameType::FlatBox);
        separator.set_color(Color::from_rgb(204, 217, 220));

        let hardware = create_tab(
            240,
            "Hardware Disk",
            "disk",
            active == Page::Scan,
            nav_tx.clone(),
            Page::Scan,
        );
        let image = create_tab(
            240,
            "Disk Image",
            "imager",
            active == Page::ImageScan,
            nav_tx.clone(),
            Page::ImageScan,
        );

        group.end();

        let mut header = Self {
            group,
            logo,
            separator,
            hardware,
            image,
        };
        header.relayout(width);
        header
    }

    pub fn relayout(&mut self, width: i32) {
        self.group.set_size(width, HEADER_HEIGHT);

        self.logo.set_pos(24, 0);
        self.logo.set_size(180, HEADER_HEIGHT);
        self.separator.set_pos(204, 18);
        self.separator.set_size(2, HEADER_HEIGHT - 36);

        let tab_w = ((width - 224) / 2).clamp(150, 240);
        let gap = 4;
        let start = ((width - (tab_w * 2 + gap)) / 2).max(210);
        self.hardware.set_pos(start, 0);
        self.hardware.set_size(tab_w, HEADER_HEIGHT);
        self.image.set_pos(start + tab_w + gap, 0);
        self.image.set_size(tab_w, HEADER_HEIGHT);
    }
}

fn create_tab(
    width: i32,
    label: &str,
    icon_name: &str,
    active: bool,
    nav_tx: Sender<Page>,
    page: Page,
) -> Group {
    let theme = Theme::global();

    let mut tab = Group::new(0, 0, width, HEADER_HEIGHT, "");
    tab.set_frame(FrameType::FlatBox);
    tab.set_color(if active { theme.primary } else { theme.header });
    tab.begin();

    let icon_size = 44;
    let mut icon = Frame::new(
        18,
        (HEADER_HEIGHT - icon_size) / 2,
        icon_size,
        icon_size,
        "",
    );
    icon.set_frame(FrameType::NoBox);
    set_icon(&mut icon, icon_name, icon_size);

    let mut text = Frame::new(72, 0, width - 80, HEADER_HEIGHT, label);
    text.set_label_color(theme.text);
    text.set_label_size(20);
    text.set_label_font(Font::HelveticaBold);
    text.set_align(Align::Left | Align::Inside);
    text.set_frame(FrameType::NoBox);

    let mut overlay = Button::new(0, 0, width, HEADER_HEIGHT, "");
    overlay.set_frame(FrameType::NoBox);
    overlay.set_color(if active { theme.primary } else { theme.header });
    overlay.clear_visible_focus();
    overlay.set_callback(move |_| {
        let _ = nav_tx.send(page);
    });

    tab.end();
    tab
}
