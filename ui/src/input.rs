// The GPUI element and input-handler integration follows Zed's Apache-2.0 input example.
// See assets/GPUI-LICENSE-APACHE.txt for the license.
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, FocusHandle, GlobalElementId, InspectorElementId, KeyBinding,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, ShapedLine, SharedString,
    Style, TextRun, UTF16Selection, Window, actions, div, fill, point, prelude::*, px, relative,
    rgb, rgba, size,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

actions!(
    kit_input,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        Home,
        End,
        SelectAll,
        Copy,
        Cut,
        Paste
    ]
);

pub fn bind_keys(cx: &mut App) {
    let modifier = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    let context = Some("KitInput");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, context),
        KeyBinding::new("delete", Delete, context),
        KeyBinding::new("left", Left, context),
        KeyBinding::new("right", Right, context),
        KeyBinding::new("shift-left", SelectLeft, context),
        KeyBinding::new("shift-right", SelectRight, context),
        KeyBinding::new("home", Home, context),
        KeyBinding::new("end", End, context),
        KeyBinding::new(&format!("{modifier}-a"), SelectAll, context),
        KeyBinding::new(&format!("{modifier}-c"), Copy, context),
        KeyBinding::new(&format!("{modifier}-x"), Cut, context),
        KeyBinding::new(&format!("{modifier}-v"), Paste, context),
    ]);
}

pub struct Input {
    pub focus: FocusHandle,
    text: String,
    placeholder: SharedString,
    secret: bool,
    caret: usize,
    anchor: usize,
    marked: Option<Range<usize>>,
    layout: Option<(ShapedLine, Bounds<Pixels>, Pixels)>,
    selecting: bool,
}

pub struct InputChanged;

impl gpui::EventEmitter<InputChanged> for Input {}

impl Input {
    pub fn new(cx: &mut App, placeholder: &'static str, secret: bool) -> Entity<Self> {
        cx.new(|cx| Self {
            focus: cx.focus_handle().tab_index(0),
            text: String::new(),
            placeholder: placeholder.into(),
            secret,
            caret: 0,
            anchor: 0,
            marked: None,
            layout: None,
            selecting: false,
        })
    }

    pub fn value(&self) -> &str {
        &self.text
    }

    pub fn set(&mut self, value: impl Into<String>, cx: &mut Context<Self>) {
        let value = value.into();
        let changed = self.text != value;
        self.text = value;
        self.caret = self.text.len();
        self.anchor = self.caret;
        self.marked = None;
        if changed {
            cx.emit(InputChanged);
        }
        cx.notify();
    }

    fn selection(&self) -> Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    fn move_to(&mut self, position: usize, extend: bool, cx: &mut Context<Self>) {
        self.caret = position;
        if !extend {
            self.anchor = position;
        }
        cx.notify();
    }

    fn previous(&self) -> usize {
        self.text
            .grapheme_indices(true)
            .rev()
            .find(|(index, _)| *index < self.caret)
            .map_or(0, |(index, _)| index)
    }

    fn next(&self) -> usize {
        self.text
            .grapheme_indices(true)
            .find(|(index, _)| *index > self.caret)
            .map_or(self.text.len(), |(index, _)| index)
    }

    fn replace(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) -> usize {
        let clean: String = text
            .chars()
            .map(|ch| if ch.is_control() { ' ' } else { ch })
            .collect();
        let limit = 2048usize.saturating_sub(self.text.len() - range.len());
        let length = clean.floor_char_boundary(limit.min(clean.len()));
        let inserted_end = range.start + length;
        let changed = self.text[range.clone()] != clean[..length];
        self.text.replace_range(range, &clean[..length]);
        self.caret = inserted_end;
        self.anchor = inserted_end;
        self.marked = None;
        if changed {
            cx.emit(InputChanged);
        }
        cx.notify();
        inserted_end
    }

    fn utf8(text: &str, offset: usize) -> usize {
        let mut count = 0;
        for (index, ch) in text.char_indices() {
            if count >= offset {
                return index;
            }
            count += ch.len_utf16();
        }
        text.len()
    }

    fn utf16(&self, byte: usize) -> usize {
        self.text[..byte].encode_utf16().count()
    }

    fn utf8_range(&self, range: Range<usize>) -> Range<usize> {
        Self::utf8(&self.text, range.start)..Self::utf8(&self.text, range.end)
    }

    fn replacement_range(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .map(|range| self.utf8_range(range))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection())
    }

    fn display_index(&self, index: usize) -> usize {
        if self.secret {
            self.text[..index].chars().count() * '•'.len_utf8()
        } else {
            index
        }
    }

    fn index_at(&self, position: Point<Pixels>) -> usize {
        let Some((line, bounds, offset)) = &self.layout else {
            return self.text.len();
        };
        if self.text.is_empty() {
            return 0;
        }
        let index = line.closest_index_for_x(position.x - bounds.left() + *offset);
        if self.secret {
            self.text
                .char_indices()
                .nth(index / '•'.len_utf8())
                .map_or(self.text.len(), |(index, _)| index)
        } else {
            index.min(self.text.len())
        }
    }

    fn copy_selection(&self, cx: &mut Context<Self>) -> bool {
        let selected = self.selection();
        if self.secret || selected.is_empty() {
            return false;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(self.text[selected].to_owned()));
        true
    }
}

impl EntityInputHandler for Input {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.utf8_range(range);
        *actual = Some(self.utf16(range.start)..self.utf16(range.end));
        if self.secret {
            None
        } else {
            Some(self.text[range].to_owned())
        }
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let range = self.selection();
        Some(UTF16Selection {
            range: self.utf16(range.start)..self.utf16(range.end),
            reversed: self.caret < self.anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked
            .as_ref()
            .map(|range| self.utf16(range.start)..self.utf16(range.end))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(self.replacement_range(range), text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.replacement_range(range);
        let start = range.start;
        let end = self.replace(range, text, cx);
        self.marked = (start < end).then_some(start..end);
        if let Some(selection) = selection {
            let inserted = &self.text[start..end];
            self.anchor = start + Self::utf8(inserted, selection.start);
            self.caret = start + Self::utf8(inserted, selection.end);
        }
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (line, _, offset) = self.layout.as_ref()?;
        let range = self.utf8_range(range);
        let x = |index| {
            (bounds.left() + line.x_for_index(self.display_index(index)) - *offset)
                .clamp(bounds.left(), bounds.right())
        };
        Some(Bounds::from_corners(
            point(x(range.start), bounds.top()),
            point(x(range.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        self.layout
            .as_ref()
            .filter(|(_, bounds, _)| bounds.contains(&position))?;
        Some(self.utf16(self.index_at(position)))
    }
}

struct TextLine(Entity<Input>);

struct LineLayout {
    line: ShapedLine,
    offset: Pixels,
    caret: Pixels,
    selected: Range<Pixels>,
}

impl IntoElement for TextLine {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for TextLine {
    type RequestLayoutState = ();
    type PrepaintState = Option<LineLayout>;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<LineLayout> {
        let input = self.0.read(cx);
        let style = window.text_style();
        let (text, color) = if input.text.is_empty() {
            (input.placeholder.clone(), style.color.opacity(0.65))
        } else if input.secret {
            ("•".repeat(input.text.chars().count()).into(), style.color)
        } else {
            (input.text.clone().into(), style.color)
        };
        let run = TextRun {
            len: text.len(),
            font: style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window.text_system().shape_line(
            text,
            style.font_size.to_pixels(window.rem_size()),
            &[run],
            None,
        );
        let caret = line.x_for_index(input.display_index(input.caret));
        let margin = px(8.);
        let mut offset = px(0.);
        if input.focus.is_focused(window) && !input.text.is_empty() {
            if let Some((_, _, previous)) = &input.layout {
                offset = *previous;
            }
            offset = offset
                .min((caret - margin).max(px(0.)))
                .max(caret - bounds.size.width + margin);
        }
        let selection = input.selection();
        let selected = line.x_for_index(input.display_index(selection.start))
            ..line.x_for_index(input.display_index(selection.end));
        Some(LineLayout {
            line,
            offset,
            caret,
            selected,
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        state: &mut Option<LineLayout>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(layout) = state.take() else {
            return;
        };
        let focus = self.0.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        let origin = point(bounds.left() - layout.offset, bounds.top());
        let focused = focus.is_focused(window);
        if focused && !layout.selected.is_empty() {
            let left = layout.selected.start;
            window.paint_quad(fill(
                Bounds::new(
                    point(origin.x + left, origin.y),
                    size(layout.selected.end - left, bounds.size.height),
                ),
                rgba(0x7a8fc766),
            ));
        }
        let _ = layout.line.paint(origin, window.line_height(), window, cx);
        if focused && layout.selected.is_empty() {
            window.paint_quad(fill(
                Bounds::new(
                    point(origin.x + layout.caret, origin.y),
                    size(px(1.5), bounds.size.height),
                ),
                rgb(0x7a8fc7),
            ));
        }
        self.0.update(cx, |input, _| {
            input.layout = Some((layout.line, bounds, layout.offset))
        });
    }
}

impl Render for Input {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("kit-field")
            .key_context("KitInput")
            .track_focus(&self.focus)
            .tab_index(0)
            .w_full()
            .min_w_0()
            .h(px(35.))
            .flex()
            .items_center()
            .px_3()
            .overflow_hidden()
            .cursor(CursorStyle::IBeam)
            .line_height(px(20.))
            .text_size(px(14.))
            .on_action(cx.listener(|v, _: &Backspace, _, cx| {
                let range = if v.caret == v.anchor {
                    v.previous()..v.caret
                } else {
                    v.selection()
                };
                v.replace(range, "", cx);
            }))
            .on_action(cx.listener(|v, _: &Delete, _, cx| {
                let range = if v.caret == v.anchor {
                    v.caret..v.next()
                } else {
                    v.selection()
                };
                v.replace(range, "", cx);
            }))
            .on_action(cx.listener(|v, _: &Left, _, cx| {
                v.move_to(
                    if v.caret == v.anchor {
                        v.previous()
                    } else {
                        v.selection().start
                    },
                    false,
                    cx,
                )
            }))
            .on_action(cx.listener(|v, _: &Right, _, cx| {
                v.move_to(
                    if v.caret == v.anchor {
                        v.next()
                    } else {
                        v.selection().end
                    },
                    false,
                    cx,
                )
            }))
            .on_action(cx.listener(|v, _: &SelectLeft, _, cx| v.move_to(v.previous(), true, cx)))
            .on_action(cx.listener(|v, _: &SelectRight, _, cx| v.move_to(v.next(), true, cx)))
            .on_action(cx.listener(|v, _: &Home, _, cx| v.move_to(0, false, cx)))
            .on_action(cx.listener(|v, _: &End, _, cx| v.move_to(v.text.len(), false, cx)))
            .on_action(cx.listener(|v, _: &SelectAll, _, cx| {
                v.anchor = 0;
                v.move_to(v.text.len(), true, cx);
            }))
            .on_action(cx.listener(|v, _: &Copy, _, cx| {
                v.copy_selection(cx);
            }))
            .on_action(cx.listener(|v, _: &Cut, _, cx| {
                if v.copy_selection(cx) {
                    v.replace(v.selection(), "", cx);
                }
            }))
            .on_action(cx.listener(|v, _: &Paste, _, cx| {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    v.replace(v.selection(), &text, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, event: &MouseDownEvent, window, cx| {
                    window.focus(&v.focus);
                    v.selecting = true;
                    v.move_to(v.index_at(event.position), event.modifiers.shift, cx);
                }),
            )
            .on_mouse_move(cx.listener(|v, event: &MouseMoveEvent, _, cx| {
                if v.selecting {
                    v.move_to(v.index_at(event.position), true, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _, _, _| v.selecting = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|v, _, _, _| v.selecting = false),
            )
            .child(TextLine(cx.entity()))
    }
}
