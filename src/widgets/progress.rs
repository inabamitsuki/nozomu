use crate::theme::{self, Theme};
use fltk::{misc::Progress, prelude::*};

/// Creates a progress bar with the theme styling
pub fn create_progress_bar(x: i32, y: i32, w: i32, h: i32) -> Progress {
    let theme = Theme::global();
    let mut progress = Progress::new(x, y, w, h, "");

    // Set colors
    progress.set_color(theme::field_color());
    progress.set_selection_color(theme.primary);

    progress
}
