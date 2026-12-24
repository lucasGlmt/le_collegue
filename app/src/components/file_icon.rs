use gpui::{App, Hsla, IntoElement, Pixels, Styled};
use gpui_component::{ActiveTheme, Icon};
use gpui_kit_assets::IconName;

use crate::i18n::tr;
use crate::theme::{self, Tint};

/// What a file holds, according to its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Pdf,
    Spreadsheet,
    Document,
    Slides,
    Text,
    Typst,
    Image,
    Audio,
    Video,
    Archive,
    Code,
    Font,
    Other,
}

impl FileKind {
    pub fn of(name: &str) -> Self {
        let extension = name.rsplit_once('.').map(|(_, extension)| extension);
        match extension.unwrap_or_default().to_lowercase().as_str() {
            "pdf" => Self::Pdf,
            "csv" | "tsv" | "xls" | "xlsx" | "ods" | "numbers" => Self::Spreadsheet,
            "doc" | "docx" | "odt" | "rtf" | "pages" => Self::Document,
            "ppt" | "pptx" | "odp" | "key" => Self::Slides,
            "txt" | "md" | "log" => Self::Text,
            "typ" => Self::Typst,
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "heic" | "tiff" => Self::Image,
            "mp3" | "wav" | "m4a" | "ogg" | "flac" => Self::Audio,
            "mp4" | "mov" | "mkv" | "webm" | "avi" => Self::Video,
            "zip" | "gz" | "tar" | "7z" | "rar" => Self::Archive,
            "json" | "yaml" | "yml" | "toml" | "xml" | "html" | "css" | "js" | "ts" | "py"
            | "rs" | "sh" | "sql" => Self::Code,
            "ttf" | "otf" | "ttc" => Self::Font,
            _ => Self::Other,
        }
    }

    pub fn name(self) -> String {
        match self {
            Self::Pdf => tr!("file-pdf"),
            Self::Spreadsheet => tr!("file-spreadsheet"),
            Self::Document => tr!("file-document"),
            Self::Slides => tr!("file-slides"),
            Self::Text => tr!("file-text"),
            Self::Typst => tr!("file-typst"),
            Self::Image => tr!("file-image"),
            Self::Audio => tr!("file-audio"),
            Self::Video => tr!("file-video"),
            Self::Archive => tr!("file-archive"),
            Self::Code => tr!("file-code"),
            Self::Font => tr!("file-font"),
            Self::Other => tr!("file-other"),
        }
    }

    fn look(self, cx: &App) -> (IconName, Hsla) {
        match self {
            Self::Pdf => (IconName::FileText, theme::tint(Tint::Red)),
            Self::Spreadsheet => (IconName::FileSpreadsheet, theme::tint(Tint::Green)),
            Self::Document | Self::Text => (IconName::FileText, theme::tint(Tint::Blue)),
            Self::Slides => (IconName::FileChartPie, theme::tint(Tint::Orange)),
            Self::Typst => (IconName::FilePen, theme::tint(Tint::Teal)),
            Self::Image => (IconName::FileImage, theme::tint(Tint::Purple)),
            Self::Audio => (IconName::FileMusic, theme::tint(Tint::Purple)),
            Self::Video => (IconName::FileVideoCamera, theme::tint(Tint::Purple)),
            Self::Archive => (IconName::FileArchive, theme::tint(Tint::Orange)),
            Self::Code => (IconName::FileCode, theme::tint(Tint::Orange)),
            Self::Font => (IconName::FileType, cx.theme().muted_foreground),
            Self::Other => (IconName::File, cx.theme().muted_foreground),
        }
    }
}

/// Shows at a glance what a file holds.
pub fn file_icon(name: &str, size: Pixels, cx: &App) -> impl IntoElement + use<> {
    let (icon, color) = FileKind::of(name).look(cx);
    Icon::new(icon).size(size).flex_none().text_color(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_come_from_the_end_of_names() {
        assert_eq!(FileKind::of("a.b.PDF"), FileKind::Pdf);
        assert_eq!(FileKind::of("pdf"), FileKind::Other);
        assert_eq!(FileKind::of("ventes.csv"), FileKind::Spreadsheet);
    }
}
