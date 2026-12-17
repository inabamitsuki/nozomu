use crate::app::Page;
use crate::theme::Theme;
use crate::widgets::{create_secondary_button, create_title, Header, HEADER_HEIGHT};
use crossbeam_channel::Sender;
use fltk::{frame::Frame, group::Group, prelude::*};
use std::cell::RefCell;
use std::rc::Rc;

pub struct AboutPage;

impl AboutPage {
    pub fn new(win_w: i32, win_h: i32, nav_tx: Sender<Page>) -> Self {
        let theme = Theme::global();
        let mut page = Group::new(0, 0, win_w, win_h, "");

        let header = Rc::new(RefCell::new(Header::new(win_w, nav_tx.clone(), Page::Menu)));

        let title_w = 200;
        let title_h = 40;
        let title = Rc::new(RefCell::new(create_title(
            0,
            0,
            title_w,
            title_h,
            "About Nozomu",
        )));

        let start_y = HEADER_HEIGHT + 72;
        let line_height = 30;

        let lines = [
            ("Nozomu".to_string(), theme.font_size + 4),
            (
                format!("Version {}", crate::util::APP_VERSION),
                theme.font_size,
            ),
            (
                "Data Recovery Utility Based on Photorec".to_string(),
                theme.font_size,
            ),
            ("Copyright © 2024 Yuruko Inaba".to_string(), theme.font_size),
            (
                "Licensed under GNU General Public License".to_string(),
                theme.font_size,
            ),
            (
                "Powered by PhotoRec by Christophe GRENIER".to_string(),
                theme.font_size,
            ),
            ("https://www.cgsecurity.org/".to_string(), theme.font_size),
        ];

        let mut line_frames: Vec<Rc<RefCell<Frame>>> = Vec::new();
        for (i, (text, size)) in lines.iter().enumerate() {
            let frame = Rc::new(RefCell::new(Frame::new(
                20,
                start_y + i as i32 * line_height,
                win_w - 40,
                line_height,
                text.as_str(),
            )));
            {
                let mut f = frame.borrow_mut();
                f.set_label_color(theme.text);
                f.set_label_size(*size);
            }
            line_frames.push(frame);
        }

        let back_btn = Rc::new(RefCell::new({
            let nav = nav_tx.clone();
            let mut b = create_secondary_button(0, 0, 180, 50, "Back");
            b.set_callback(move |_| {
                let _ = nav.send(Page::Settings);
            });
            b
        }));

        let layout_header = header.clone();
        let rel = (title.clone(), back_btn.clone());
        let relayout = move |w: i32, h: i32| {
            layout_header.borrow_mut().relayout(w);
            rel.0
                .borrow_mut()
                .set_pos((w - title_w) / 2, HEADER_HEIGHT + 12);
            rel.1.borrow_mut().set_pos(w - 200, h - 64);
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
