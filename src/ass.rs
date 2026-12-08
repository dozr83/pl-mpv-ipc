/// ASS anchor points used by [`AssText::at`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssAlign {
    TopLeft,
    TopCenter,
    TopRight,
    MiddleLeft,
    Center,
    MiddleRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl AssAlign {
    fn code(self) -> u8 {
        match self {
            Self::BottomLeft => 1,
            Self::BottomCenter => 2,
            Self::BottomRight => 3,
            Self::MiddleLeft => 4,
            Self::Center => 5,
            Self::MiddleRight => 6,
            Self::TopLeft => 7,
            Self::TopCenter => 8,
            Self::TopRight => 9,
        }
    }
}

/// Builds the common ASS tag prefix for an `osd-overlay` event.
#[derive(Debug, Clone)]
pub struct AssText {
    text: String,
    at: Option<(i32, i32, AssAlign)>,
    font_size: Option<u32>,
    color: Option<String>,
    outline: Option<(u32, String)>,
}

impl AssText {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_string(),
            at: None,
            font_size: None,
            color: None,
            outline: None,
        }
    }

    /// Sets the canvas position and anchor point.
    pub fn at(mut self, x: i32, y: i32, align: AssAlign) -> Self {
        self.at = Some((x, y, align));
        self
    }

    pub fn font_size(mut self, size: u32) -> Self {
        self.font_size = Some(size);
        self
    }

    /// `hex` is `#RRGGBB` or `RRGGBB`.
    pub fn color(mut self, hex: &str) -> Self {
        self.color = Some(hex.to_string());
        self
    }

    /// Sets outline width and color. `hex` is `#RRGGBB` or `RRGGBB`.
    pub fn outline(mut self, width: u32, hex: &str) -> Self {
        self.outline = Some((width, hex.to_string()));
        self
    }

    /// Returns the `data` string for `osd_overlay`.
    pub fn build(self) -> String {
        let mut tags = String::new();
        if let Some((x, y, align)) = self.at {
            tags.push_str(&format!(
                "\\an{}\\pos({},{})",
                align.code(),
                x,
                y
            ));
        }
        if let Some(size) = self.font_size {
            tags.push_str(&format!("\\fs{}", size));
        }
        if let Some(hex) = self.color.as_deref() {
            if let Some(color) = ass_color(hex) {
                tags.push_str(&format!("\\1c{}", color));
            }
        }
        if let Some((width, hex)) = self.outline.as_ref() {
            tags.push_str(&format!("\\bord{}", width));
            if let Some(color) = ass_color(hex) {
                tags.push_str(&format!("\\3c{}", color));
            }
            tags.push_str("\\3a&H00&");
        }
        tags.push_str("\\shad0");
        format!("{{{}}}{}", tags, escape_text(&self.text))
    }
}

fn escape_text(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\\N")
}

/// Convert `#RRGGBB` to ASS `&HBBGGRR&`.
fn ass_color(hex: &str) -> Option<String> {
    let hex = hex.strip_prefix('#').unwrap_or(hex);
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let r = &hex[0..2];
    let g = &hex[2..4];
    let b = &hex[4..6];
    Some(format!("&H{}{}{}&", b, g, r).to_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_left_text_matches_app_shape() {
        let data = AssText::new("Hello")
            .at(20, 15, AssAlign::TopLeft)
            .font_size(50)
            .color("#FFFFFF")
            .outline(25, "#000000")
            .build();
        assert_eq!(
            data,
            r"{\an7\pos(20,15)\fs50\1c&HFFFFFF&\bord25\3c&H000000&\3a&H00&\shad0}Hello"
        );
    }

    #[test]
    fn newline_becomes_ass_break() {
        let data = AssText::new("a\nb").build();
        assert_eq!(data, r"{\shad0}a\Nb");
    }

    #[test]
    fn colors_are_converted_to_bgr() {
        assert_eq!(ass_color("#112233").as_deref(), Some("&H332211&"));
        assert_eq!(ass_color("112233").as_deref(), Some("&H332211&"));
        assert_eq!(ass_color("bad"), None);
    }
}
