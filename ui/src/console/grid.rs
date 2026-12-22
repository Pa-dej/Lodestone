use super::{
    session::Session,
    trail::{CursorTrail, TrailFrame, cursor_rect},
};
use crate::theme::{Theme, mix};
use alacritty_terminal::{
    event::WindowSize,
    grid::Dimensions,
    index::{Column, Side},
    term::{cell::Flags, color::Colors, point_to_viewport},
    vte::ansi::{Color, CursorShape, NamedColor, Rgb},
};
use gpui::{
    App, Bounds, ContentMask, Font, FontStyle, FontWeight, Pixels, Point, ShapedLine, SharedString,
    StrikethroughStyle, TextRun, UnderlineStyle, Window, fill, point, px, rgb, size,
};

const FONT_SIZE: Pixels = px(15.);
const LINE_HEIGHT: Pixels = px(20.);
const PADDING: Pixels = px(8.);

pub const TERMINAL_FONTS: [&[u8]; 4] = [
    include_bytes!("../../../assets/CaskaydiaCoveNerdFontMono-Regular.ttf"),
    include_bytes!("../../../assets/CaskaydiaCoveNerdFontMono-Bold.ttf"),
    include_bytes!("../../../assets/CaskaydiaCoveNerdFontMono-Italic.ttf"),
    include_bytes!("../../../assets/CaskaydiaCoveNerdFontMono-BoldItalic.ttf"),
];

fn terminal_font() -> Font {
    gpui::font("CaskaydiaCove Nerd Font Mono")
}

#[derive(Clone, Copy)]
pub(super) struct GridGeometry {
    pub area: Bounds<Pixels>,
    origin: Point<Pixels>,
    cell_width: Pixels,
    pub size: WindowSize,
}

impl GridGeometry {
    pub fn new(area: Bounds<Pixels>, window: &Window) -> Self {
        let text = window.text_system();
        let font = text.resolve_font(&terminal_font());
        let cell_width = text
            .em_advance(font, FONT_SIZE)
            .unwrap_or(px(8.))
            .max(px(1.));
        let columns = ((area.size.width - PADDING * 2.) / cell_width).floor() as u16;
        let rows = ((area.size.height - PADDING * 2.) / LINE_HEIGHT).floor() as u16;
        let scale = window.scale_factor();
        Self {
            area,
            origin: area.origin + point(PADDING, PADDING),
            cell_width,
            size: WindowSize {
                num_lines: rows.clamp(1, i16::MAX as u16),
                num_cols: columns.clamp(2, i16::MAX as u16),
                cell_width: f32::from(cell_width * scale).round() as u16,
                cell_height: f32::from(LINE_HEIGHT * scale).round() as u16,
            },
        }
    }

    pub fn hit(&self, position: Point<Pixels>) -> (alacritty_terminal::index::Point<usize>, Side) {
        let x = ((position.x - self.origin.x) / self.cell_width).max(0.);
        let y = ((position.y - self.origin.y) / LINE_HEIGHT).max(0.);
        let column = (x as usize).min(usize::from(self.size.num_cols) - 1);
        let line = (y as usize).min(usize::from(self.size.num_lines) - 1);
        let side = if x - (column as f32) < 0.5 {
            Side::Left
        } else {
            Side::Right
        };
        (
            alacritty_terminal::index::Point::new(line, Column(column)),
            side,
        )
    }

    pub fn cells(&self, row: usize, column: usize, count: usize) -> Bounds<Pixels> {
        Bounds::new(
            self.origin + point(self.cell_width * column as f32, LINE_HEIGHT * row as f32),
            size(self.cell_width * count as f32, LINE_HEIGHT),
        )
    }
}

fn packed(color: Rgb) -> u32 {
    u32::from_be_bytes([0, color.r, color.g, color.b])
}

pub(super) fn palette_color(index: usize, colors: &Colors, theme: Theme) -> u32 {
    if let Some(color) = colors[index] {
        return packed(color);
    }
    const ANSI: [u32; 16] = [
        0x0c0c0c, 0xc50f1f, 0x13a10e, 0xc19c00, 0x0037da, 0x881798, 0x3a96dd, 0xcccccc, 0x767676,
        0xe74856, 0x16c60c, 0xf9f1a5, 0x3b78ff, 0xb4009e, 0x61d6d6, 0xf2f2f2,
    ];
    match index {
        0..=15 => ANSI[index],
        16..=231 => {
            let cube = index - 16;
            let channel = |value| if value == 0 { 0 } else { 55 + value * 40 };
            (channel(cube / 36) << 16 | channel(cube / 6 % 6) << 8 | channel(cube % 6)) as u32
        }
        232..=255 => (8 + 10 * (index as u32 - 232)) * 0x010101,
        index if index == NamedColor::Background as usize => theme.panel,
        index if index == NamedColor::Cursor as usize => theme.ink,
        index
            if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&index) =>
        {
            mix(
                ANSI[index - NamedColor::DimBlack as usize],
                theme.surface,
                0.35,
            )
        }
        index if index == NamedColor::DimForeground as usize => theme.muted,
        _ => theme.ink,
    }
}

fn resolve(color: Color, colors: &Colors, theme: Theme) -> u32 {
    match color {
        Color::Spec(color) => packed(color),
        Color::Named(color) => palette_color(color as usize, colors, theme),
        Color::Indexed(index) => palette_color(index.into(), colors, theme),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CellStyle {
    fg: u32,
    bg: u32,
    bold: bool,
    italic: bool,
    underline: Option<(Flags, u32)>,
    strike: bool,
}

impl CellStyle {
    fn run(self, len: usize) -> TextRun {
        let mut font = terminal_font();
        if self.bold {
            font.weight = FontWeight::BOLD;
        }
        if self.italic {
            font.style = FontStyle::Italic;
        }
        TextRun {
            len,
            font,
            color: rgb(self.fg).into(),
            background_color: None,
            underline: None,
            strikethrough: self.strike.then_some(StrikethroughStyle {
                thickness: px(1.),
                color: None,
            }),
        }
    }
}

struct GridRun {
    row: usize,
    start: usize,
    end: usize,
    text: String,
    style: CellStyle,
}

fn foreground(color: Color, flags: Flags, colors: &Colors, theme: Theme) -> u32 {
    let color = match color {
        Color::Named(name) if flags.contains(Flags::BOLD) && (name as usize) < 8 => {
            Color::Named(name.to_bright())
        }
        _ => color,
    };
    resolve(color, colors, theme)
}

fn cursor_state(
    shape: CursorShape,
    focused: bool,
    blinking: bool,
    off: bool,
) -> (CursorShape, bool) {
    let enabled = focused && blinking && shape != CursorShape::Hidden;
    let shape = if enabled && off {
        CursorShape::Hidden
    } else if !focused && shape != CursorShape::Hidden {
        CursorShape::HollowBlock
    } else {
        shape
    };
    (shape, enabled)
}

pub(super) struct Frame {
    pub blinking: bool,
    background: u32,
    runs: Vec<GridRun>,
    cursor: Option<(Bounds<Pixels>, CursorShape, u32)>,
    trail: Option<TrailFrame>,
    scrollbar: Option<(Bounds<Pixels>, u32)>,
}

impl Frame {
    pub fn read(
        session: &Session,
        geometry: GridGeometry,
        theme: Theme,
        focused: bool,
        blink_off: bool,
        trail: Option<&mut CursorTrail>,
    ) -> Self {
        let term = session.terminal.lock();
        let content = term.renderable_content();
        let colors = content.colors;
        let background = palette_color(NamedColor::Background as usize, colors, theme);
        let cursor_color = palette_color(NamedColor::Cursor as usize, colors, theme);
        let cursor = content.cursor;
        let (cursor_shape, blinking) = cursor_state(
            cursor.shape,
            focused,
            term.cursor_style().blinking,
            blink_off,
        );
        let mut cursor_columns = 1;
        let mut runs: Vec<GridRun> = Vec::new();
        for indexed in content.display_iter {
            let Some(point) = point_to_viewport(content.display_offset, indexed.point) else {
                continue;
            };
            let cell = indexed.cell;
            let flags = cell.flags;
            if flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let mut fg = foreground(cell.fg, flags, colors, theme);
            let mut bg = resolve(cell.bg, colors, theme);
            if flags.contains(Flags::DIM) {
                fg = mix(fg, bg, 0.35);
            }
            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if content.selection.is_some_and(|selection| {
                selection.contains_cell(&indexed, cursor.point, cursor_shape)
            }) {
                bg = mix(bg, theme.accent, 0.42);
            }
            if cursor.point == indexed.point && cursor_shape == CursorShape::Block {
                fg = background;
                bg = cursor_color;
            }
            let style = CellStyle {
                fg,
                bg,
                bold: flags.contains(Flags::BOLD),
                italic: flags.contains(Flags::ITALIC),
                underline: (!flags.contains(Flags::HIDDEN)
                    && flags.intersects(Flags::ALL_UNDERLINES))
                .then(|| {
                    (
                        flags & Flags::ALL_UNDERLINES,
                        cell.underline_color()
                            .map_or(fg, |color| resolve(color, colors, theme)),
                    )
                }),
                strike: flags.contains(Flags::STRIKEOUT) && !flags.contains(Flags::HIDDEN),
            };
            let column = point.column.0;
            let columns = if flags.contains(Flags::WIDE_CHAR) {
                2
            } else {
                1
            };
            if indexed.point == cursor.point && cursor.shape == CursorShape::Block {
                cursor_columns = columns;
            }
            let characters = if flags.intersects(Flags::HIDDEN | Flags::LEADING_WIDE_CHAR_SPACER)
                || cell.c == '\t'
            {
                ' '
            } else {
                cell.c
            };
            let combining = cell.zerowidth().filter(|_| !flags.contains(Flags::HIDDEN));
            let is_isolated = columns != 1 || combining.is_some() || !characters.is_ascii();
            if !is_isolated
                && let Some(last) = runs.last_mut()
                && last.row == point.line
                && last.end == column
                && last.style == style
                && last.text.is_ascii()
            {
                last.end += 1;
                last.text.push(characters);
            } else {
                let mut text = String::from(characters);
                if let Some(combining) = combining {
                    text.extend(combining);
                }
                runs.push(GridRun {
                    row: point.line,
                    start: column,
                    end: column + columns,
                    text,
                    style,
                });
            }
        }
        let shape = cursor.shape;
        let cursor = point_to_viewport(content.display_offset, cursor.point)
            .filter(|point| point.line < usize::from(geometry.size.num_lines))
            .map(|point| {
                (
                    geometry.cells(point.line, point.column.0, cursor_columns),
                    cursor_shape,
                    cursor_color,
                )
            });
        let trail = trail.and_then(|state| {
            let target = cursor
                .filter(|_| focused && content.display_offset == 0)
                .map(|(bounds, _, _)| bounds);
            state.update(target, shape, std::time::Instant::now())
        });
        let history = term.history_size();
        let scrollbar = (history > 0).then(|| {
            let height = (geometry.area.size.height - PADDING * 2.).max(px(1.));
            let fraction = term.screen_lines() as f32 / term.total_lines() as f32;
            let thumb = (height * fraction).clamp(px(20.).min(height), height);
            let progress = 1. - content.display_offset as f32 / history as f32;
            let origin = point(
                geometry.area.right() - px(4.),
                geometry.origin.y + (height - thumb) * progress,
            );
            (Bounds::new(origin, size(px(2.), thumb)), theme.edge)
        });
        Self {
            trail,
            blinking: blinking && cursor.is_some(),
            background,
            runs,
            cursor,
            scrollbar,
        }
    }

    pub fn cursor_bounds(&self) -> Option<Bounds<Pixels>> {
        self.cursor.map(|(bounds, _, _)| bounds)
    }

    pub fn paint(
        self,
        geometry: GridGeometry,
        composition: &str,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(
            Some(ContentMask {
                bounds: geometry.area,
            }),
            |window| {
                window.paint_quad(fill(geometry.area, rgb(self.background)).corner_radii(gpui::Corners {
                    bottom_left: px(8.),
                    bottom_right: px(8.),
                    ..Default::default()
                }));
                // Paint cell backgrounds before text so the next run cannot clip an italic overhang.
                for run in &self.runs {
                    if run.style.bg != self.background {
                        window.paint_quad(fill(
                            geometry.cells(run.row, run.start, run.end - run.start),
                            rgb(run.style.bg),
                        ));
                    }
                }
                if let (Some(trail), Some((_, _, color))) = (self.trail, self.cursor) {
                    trail.paint(color, window);
                    window.request_animation_frame();
                }
                for mut run in self.runs {
                    let bounds = geometry.cells(run.row, run.start, run.end - run.start);
                    if let Some((kind, color)) = run.style.underline {
                        paint_underline(bounds, kind, color, window);
                    }
                    if !run.style.strike {
                        run.text.truncate(run.text.trim_end_matches(' ').len());
                    }
                    if !run.text.is_empty() {
                        let style = run.style.run(run.text.len());
                        paint_line(run.text.into(), style, bounds.origin, window, cx);
                    }
                }
                if let Some((bounds, shape, color)) = self.cursor {
                    paint_cursor(bounds, shape, color, window);
                    if !composition.is_empty() {
                        let text: SharedString = composition.to_owned().into();
                        let run = TextRun {
                            len: text.len(),
                            font: terminal_font(),
                            color: rgb(color).into(),
                            background_color: Some(rgb(self.background).into()),
                            underline: Some(UnderlineStyle {
                                thickness: px(1.),
                                ..Default::default()
                            }),
                            strikethrough: None,
                        };
                        paint_line(text, run, bounds.origin, window, cx);
                    }
                }
                if let Some((bounds, color)) = self.scrollbar {
                    window.paint_quad(fill(bounds, rgb(color)));
                }
            },
        );
    }
}

fn paint_underline(bounds: Bounds<Pixels>, kind: Flags, color: u32, window: &mut Window) {
    let bottom = bounds.bottom() - px(2.);
    let wavy = kind.contains(Flags::UNDERCURL);
    let style = UnderlineStyle {
        color: Some(rgb(color).into()),
        thickness: px(1.),
        wavy,
    };
    if kind.intersects(Flags::DOTTED_UNDERLINE | Flags::DASHED_UNDERLINE) {
        let dash = if kind.contains(Flags::DOTTED_UNDERLINE) {
            px(1.)
        } else {
            px(4.)
        };
        let mut x = bounds.left();
        while x < bounds.right() {
            window.paint_underline(point(x, bottom), dash.min(bounds.right() - x), &style);
            x += dash + px(2.);
        }
    } else {
        let mut line =
            |y| window.paint_underline(point(bounds.left(), y), bounds.size.width, &style);
        line(if wavy { bottom - px(2.) } else { bottom });
        if kind.contains(Flags::DOUBLE_UNDERLINE) {
            line(bottom - px(2.));
        }
    }
}

fn paint_line(
    text: SharedString,
    run: TextRun,
    origin: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let line: ShapedLine = window
        .text_system()
        .shape_line(text, FONT_SIZE, &[run], None);
    let _ = line.paint(origin, LINE_HEIGHT, window, cx);
}

fn paint_cursor(bounds: Bounds<Pixels>, shape: CursorShape, color: u32, window: &mut Window) {
    let bounds = cursor_rect(bounds, shape);
    let width = bounds.size.width;
    let height = bounds.size.height;
    let stroke = px(1.);
    let mut draw = |x, y, width, height| {
        window.paint_quad(fill(
            Bounds::new(bounds.origin + point(x, y), size(width, height)),
            rgb(color),
        ));
    };
    match shape {
        CursorShape::Beam | CursorShape::Underline => draw(px(0.), px(0.), width, height),
        CursorShape::HollowBlock => {
            draw(px(0.), px(0.), width, stroke);
            draw(px(0.), height - stroke, width, stroke);
            draw(px(0.), px(0.), stroke, height);
            draw(width - stroke, px(0.), stroke, height);
        }
        CursorShape::Block | CursorShape::Hidden => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn nerd_icons_use_one_terminal_cell() {
        let app = gpui::Application::headless();
        let text = app.text_system();
        text.add_fonts(TERMINAL_FONTS.map(std::borrow::Cow::Borrowed).into())
            .unwrap();
        let mut font = terminal_font();
        assert!(
            text.all_font_names()
                .iter()
                .any(|name| name == font.family.as_ref())
        );
        for weight in [FontWeight::NORMAL, FontWeight::BOLD] {
            for style in [FontStyle::Normal, FontStyle::Italic] {
                font.weight = weight;
                font.style = style;
                let id = text.resolve_font(&font);
                let cell = text.em_advance(id, FONT_SIZE).unwrap();
                for ch in ['Я', '\u{e0b0}', '\u{f07b}', '\u{f120}', '\u{f024b}'] {
                    assert_eq!(text.advance(id, FONT_SIZE, ch).unwrap().width, cell);
                }
            }
        }
    }

    #[test]
    fn blink_respects_focus_visibility_and_steady_shapes() {
        use CursorShape::*;
        for shape in [Block, Beam, Underline] {
            assert_eq!(cursor_state(shape, true, true, false), (shape, true));
            assert_eq!(cursor_state(shape, true, true, true), (Hidden, true));
            assert_eq!(cursor_state(shape, true, false, true), (shape, false));
            assert_eq!(cursor_state(shape, false, true, true), (HollowBlock, false));
        }
        assert_eq!(cursor_state(Hidden, false, true, false), (Hidden, false));
        assert_eq!(cursor_state(Hidden, true, true, false), (Hidden, false));
    }

    #[test]
    fn bold_brightens_basic_colors_without_changing_explicit_colors() {
        let theme = Theme::new(&Default::default(), true);
        let mut colors = Colors::default();
        let red = Color::Named(NamedColor::Red);
        assert_eq!(foreground(red, Flags::empty(), &colors, theme), 0xc50f1f);
        assert_eq!(foreground(red, Flags::BOLD, &colors, theme), 0xe74856);
        let custom = Rgb { r: 1, g: 2, b: 3 };
        colors[NamedColor::BrightRed] = Some(custom);
        assert_eq!(foreground(red, Flags::BOLD, &colors, theme), 0x010203);
        for (color, expected) in [
            (Color::Indexed(1), 0xc50f1f),
            (Color::Indexed(196), 0xff0000),
            (Color::Indexed(255), 0xeeeeee),
            (Color::Spec(custom), 0x010203),
        ] {
            assert_eq!(foreground(color, Flags::BOLD, &colors, theme), expected);
        }
    }
}
