use fltk::{image::PngImage, prelude::*};

const BACK: &[u8] = include_bytes!("../../icon/main-icon/back.png");
const DISK: &[u8] = include_bytes!("../../icon/main-icon/disk.png");
const FORWARD: &[u8] = include_bytes!("../../icon/main-icon/forward.png");
const HEX: &[u8] = include_bytes!("../../icon/main-icon/hex.png");
const IMAGER: &[u8] = include_bytes!("../../icon/main-icon/imager.png");
const OK: &[u8] = include_bytes!("../../icon/main-icon/ok.png");
const PC: &[u8] = include_bytes!("../../icon/main-icon/pc.png");
const STOP: &[u8] = include_bytes!("../../icon/main-icon/stop.png");
const UP: &[u8] = include_bytes!("../../icon/main-icon/up.png");
const USB_EXT: &[u8] = include_bytes!("../../icon/usb-icon/1.png");
const USB_NTFS: &[u8] = include_bytes!("../../icon/usb-icon/3.png");
const USB_FAT: &[u8] = include_bytes!("../../icon/usb-icon/5.png");
const USB_EXFAT: &[u8] = include_bytes!("../../icon/usb-icon/8.png");

fn load(name: &str, size: i32) -> Option<PngImage> {
    let data = match name {
        "back" => BACK,
        "disk" => DISK,
        "forward" => FORWARD,
        "hex" => HEX,
        "imager" => IMAGER,
        "ok" => OK,
        "pc" => PC,
        "stop" => STOP,
        "up" => UP,
        "usb_ext" => USB_EXT,
        "usb_ntfs" => USB_NTFS,
        "usb_fat" => USB_FAT,
        "usb_exfat" => USB_EXFAT,
        _ => return None,
    };

    let mut image = PngImage::from_data(data).ok()?;
    image.scale(size, size, true, true);
    Some(image)
}

/// Attach one of the bundled icons to a widget.
pub fn set_icon<W: WidgetExt>(widget: &mut W, name: &str, size: i32) {
    if let Some(image) = load(name, size) {
        widget.set_image(Some(image));
    }
}
