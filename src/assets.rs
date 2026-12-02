use std::borrow::Cow;

use anyhow::Result;
use gpui::{AssetSource, SharedString, Svg, prelude::*, svg};

macro_rules! embed {
    ($($path:literal),* $(,)?) => {
        const FILES: &[(&str, &[u8])] = &[
            $(($path, include_bytes!(concat!("../assets/", $path)))),*
        ];
    };
}

embed!(
    "logo.svg",
    "icons/panel-left.svg",
    "icons/x.svg",
    "icons/minus.svg",
    "icons/plus.svg",
    "icons/square.svg",
    "icons/copy.svg",
    "icons/play.svg",
    "icons/pause.svg",
    "icons/skip-back.svg",
    "icons/skip-forward.svg",
    "icons/rewind.svg",
    "icons/fast-forward.svg",
    "icons/volume-2.svg",
    "icons/volume-x.svg",
    "icons/chevron-down.svg",
    "icons/chevron-right.svg",
    "icons/folder.svg",
    "icons/film.svg",
    "icons/hard-drive.svg",
    "icons/arrow-up.svg",
    "icons/settings.svg",
    "icons/keyboard.svg",
    "icons/folder-open.svg",
    "icons/check.svg",
    "icons/eye.svg",
    "icons/eye-off.svg",
    "icons/star.svg",
    "icons/star-filled.svg",
    "icons/bookmark-plus.svg",
    "icons/scissors.svg",
    "icons/undo-2.svg",
    "icons/trash-2.svg",
    "icons/save.svg",
);

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(FILES.iter().find(|(p, _)| *p == path).map(|(_, b)| Cow::Borrowed(*b)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(FILES.iter().filter(|(p, _)| p.starts_with(path)).map(|(p, _)| SharedString::from(*p)).collect())
    }
}

/// 16 px Lucide icon. Svg does not inherit text color: callers must set `.text_color`.
pub fn icon(name: &'static str) -> Svg {
    svg().path(format!("icons/{name}.svg")).size_4().flex_none()
}
