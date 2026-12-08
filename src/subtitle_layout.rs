/// ASS virtual canvas height. Passing 0 to `osd-overlay` makes libass fall
/// back to 288, so the crate always sends 720.
pub const OSD_PLAY_RES_Y: f64 = 720.0;

/// One spacer line is this multiple of the font size.
pub const SPACER_STEP_RATIO: f64 = 1.25;

const DEFAULT_WHITE_BAR_H_PCT: f64 = 20.0;

/// Highest spacer count that still keeps the block's bottom edge inside
/// the canvas.
pub fn max_spacer(font_size: f64, bottom_gap: f64) -> f64 {
    let step = (font_size * SPACER_STEP_RATIO).max(1.0);
    (((OSD_PLAY_RES_Y - bottom_gap.max(0.0)) / step).floor() - 1.0).max(0.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SubtitleStyle {
    /// White text with a black outline.
    Plain,
    /// Black text with a white outline.
    Black,
    /// A white bar with black text.
    WhiteBg { width_pct: f64, height_pct: f64 },
}

impl Default for SubtitleStyle {
    fn default() -> Self {
        Self::Plain
    }
}

/// Builds the `data` string for a bottom-anchored subtitle overlay.
#[derive(Debug, Clone)]
pub struct SubtitleLayout {
    text: String,
    font_size: f64,
    aspect: f64,
    x_pct: f64,
    bottom_gap: f64,
    spacer_lines: f64,
    top_gap: f64,
    style: SubtitleStyle,
}

impl SubtitleLayout {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_string(),
            font_size: 60.0,
            aspect: 16.0 / 9.0,
            x_pct: 50.0,
            bottom_gap: 0.0,
            spacer_lines: 1.0,
            top_gap: 0.0,
            style: SubtitleStyle::Plain,
        }
    }

    /// Font size in 720-canvas units.
    pub fn font_size(mut self, size: f64) -> Self {
        self.font_size = size;
        self
    }

    /// Video width / height. Only used to compute the canvas width.
    pub fn aspect(mut self, ratio: f64) -> Self {
        self.aspect = ratio;
        self
    }

    /// Horizontal position: 0 = left, 50 = center, 100 = right.
    pub fn x_pct(mut self, pct: f64) -> Self {
        self.x_pct = pct;
        self
    }

    /// Raise the bottom edge by this many 720-canvas pixels.
    pub fn bottom_gap(mut self, px: f64) -> Self {
        self.bottom_gap = px;
        self
    }

    /// Reserve this many lines below the text; each line is
    /// `font_size * 1.25`.
    pub fn spacer_lines(mut self, n: f64) -> Self {
        self.spacer_lines = n;
        self
    }

    /// Lower bound for the white bar's top y. Only applies to WhiteBg.
    /// `0` disables the clamp.
    pub fn top_gap(mut self, px: f64) -> Self {
        self.top_gap = px;
        self
    }

    pub fn style(mut self, style: SubtitleStyle) -> Self {
        self.style = style;
        self
    }

    /// Returns the `data` string for `osd_overlay`.
    pub fn build(self) -> String {
        let res_x = (OSD_PLAY_RES_Y * self.aspect).round().max(640.0) as i64;
        let x = res_x as f64 * self.x_pct / 100.0;
        let n = self
            .spacer_lines
            .clamp(0.0, max_spacer(self.font_size, self.bottom_gap));
        let step = self.font_size * SPACER_STEP_RATIO;

        match self.style {
            SubtitleStyle::Plain => {
                let y = (OSD_PLAY_RES_Y
                    - self.bottom_gap.max(0.0)
                    - n * step)
                    .max(step);
                let style = format!("\\bord3\\shad0\\fs{}", self.font_size);
                format!(
                    "{{\\an2\\pos({:.0},{:.0}){}}}{}",
                    x,
                    y,
                    style,
                    escape_plain(&self.text)
                )
            }
            SubtitleStyle::Black => {
                let y = (OSD_PLAY_RES_Y
                    - self.bottom_gap.max(0.0)
                    - n * step)
                    .max(step);
                let style = format!(
                    "\\bord2\\shad0\\1c&H000000&\\3c&HFFFFFF&\\fs{}",
                    self.font_size
                );
                format!(
                    "{{\\an2\\pos({:.0},{:.0}){}}}{}",
                    x,
                    y,
                    style,
                    escape_plain(&self.text)
                )
            }
            SubtitleStyle::WhiteBg {
                width_pct,
                height_pct,
            } => {
                let pct = if height_pct > 0.0 {
                    height_pct
                } else {
                    DEFAULT_WHITE_BAR_H_PCT
                };
                let h =
                    OSD_PLAY_RES_Y * (pct / 100.0).clamp(0.05, 1.0);
                let bottom = self.bottom_gap.max(0.0) + n * step;
                let top = (OSD_PLAY_RES_Y - bottom - h)
                    .max(self.top_gap.max(0.0));

                let ratio = (width_pct / 100.0).clamp(0.1, 1.0);
                let bar_w =
                    (res_x as f64 * ratio).round().max(1.0);
                let left = (x - bar_w / 2.0).round();

                let bg = format!(
                    "{{\\an7\\pos({:.0},{:.0})\\p1\\bord0\\shad0\\1c&HFFFFFF&}}\
                     m 0 0 l {w:.0} 0 l {w:.0} {h:.0} l 0 {h:.0} l 0 0",
                    left,
                    top,
                    w = bar_w,
                    h = h,
                );
                let fg = format!(
                    "{{\\an2\\pos({:.0},{:.0})\\fs{}\\bord0\\shad0\\1c&H000000&}}{}",
                    x,
                    top + h,
                    self.font_size,
                    escape_white_bg(&self.text)
                );
                format!("{}\n{}", bg, fg)
            }
        }
    }
}

fn escape_plain(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\\N")
}

fn escape_white_bg(text: &str) -> String {
    text.split('\n')
        .map(|line| line.trim())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\\N")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spacer_limit_matches_app() {
        assert_eq!(max_spacer(60.0, 0.0), 8.0);
        assert_eq!(max_spacer(60.0, 75.0), 7.0);
    }

    #[test]
    fn plain_subtitle_matches_app_coordinates() {
        let data = SubtitleLayout::new("Hello")
            .font_size(60.0)
            .aspect(16.0 / 9.0)
            .x_pct(50.0)
            .bottom_gap(0.0)
            .spacer_lines(1.0)
            .style(SubtitleStyle::Plain)
            .build();
        assert_eq!(
            data,
            r"{\an2\pos(640,645)\bord3\shad0\fs60}Hello"
        );
    }

    #[test]
    fn black_subtitle_uses_inverted_colors() {
        let data = SubtitleLayout::new("Hello")
            .font_size(60.0)
            .aspect(16.0 / 9.0)
            .style(SubtitleStyle::Black)
            .build();
        assert!(data.contains(r"\1c&H000000&"));
        assert!(data.contains(r"\3c&HFFFFFF&"));
    }

    #[test]
    fn white_bar_matches_app_coordinates() {
        let data = SubtitleLayout::new("Hello")
            .font_size(60.0)
            .aspect(16.0 / 9.0)
            .x_pct(50.0)
            .bottom_gap(0.0)
            .spacer_lines(1.0)
            .top_gap(0.0)
            .style(SubtitleStyle::WhiteBg {
                width_pct: 90.0,
                height_pct: 20.0,
            })
            .build();
        assert!(data.contains(r"\an7\pos(64,501)"));
        assert!(data.contains(r"\an2\pos(640,645)"));
        assert!(data.contains(r"\fs60\bord0\shad0\1c&H000000&"));
    }

    #[test]
    fn zero_bar_height_uses_default_20_percent() {
        let data = SubtitleLayout::new("Hello")
            .aspect(16.0 / 9.0)
            .style(SubtitleStyle::WhiteBg {
                width_pct: 90.0,
                height_pct: 0.0,
            })
            .build();
        assert!(data.contains("l 1152 144 l 0 144"));
    }
}
