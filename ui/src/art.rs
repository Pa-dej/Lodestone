use gpui::{Image, ImageFormat, IntoElement, PathBuilder, Styled, canvas, point, px, rgb};
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::PathBuf,
    sync::{Arc, LazyLock},
};

#[derive(Deserialize)]
struct AvatarAssets {
    shapes: Vec<String>,
    colors: Vec<(String, String)>,
    paths: Vec<String>,
    variants: Vec<Vec<(usize, String)>>,
}

static AVATARS: LazyLock<AvatarAssets> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/avatars.json")).expect("valid bundled avatars")
});

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Avatar {
    pub shape: usize,
    pub color: usize,
    pub tone: usize,
}

impl Default for Avatar {
    fn default() -> Self {
        Self {
            shape: 0,
            color: 2,
            tone: 0,
        }
    }
}

impl Avatar {
    pub fn validated(mut self) -> Self {
        self.shape %= AVATARS.shapes.len();
        self.color %= AVATARS.colors.len();
        self.tone %= 3;
        self
    }

    pub fn shapes() -> &'static [String] {
        &AVATARS.shapes
    }

    pub fn colors() -> impl Iterator<Item = (&'static str, u32)> {
        AVATARS
            .colors
            .iter()
            .map(|(name, hex)| (name.as_str(), u32::from_str_radix(&hex[1..], 16).unwrap()))
    }

    pub fn color_name(self) -> &'static str {
        &AVATARS.colors[self.color].0
    }

    pub fn svg(self) -> String {
        let (_, background) = &AVATARS.colors[self.color];
        let (path, original_ink) = &AVATARS.variants[self.shape][self.color];
        let ink = match self.tone {
            1 => "#141413",
            2 => "#FAF9F5",
            _ => original_ink,
        };
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="28" height="28" viewBox="0 0 28 28" fill="none"><circle cx="14" cy="14" r="14" fill="{background}"/><path d="{}" fill="{ink}"/></svg>"#,
            AVATARS.paths[*path]
        )
    }

    pub fn preview(self) -> io::Result<Arc<Image>> {
        Ok(Arc::new(Image::from_bytes(ImageFormat::Png, self.png()?)))
    }

    pub fn save_png(self) -> io::Result<PathBuf> {
        use std::io::Write;
        let folder = dirs::download_dir()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Downloads"))?;
        let mut file = tempfile::Builder::new()
            .prefix("kit-avatar-")
            .suffix(".png")
            .tempfile_in(folder)?;
        file.write_all(&self.png()?)?;
        let (_, path) = file.keep()?;
        Ok(path)
    }

    fn png(self) -> io::Result<Vec<u8>> {
        let tree = resvg::usvg::Tree::from_str(&self.svg(), &Default::default())
            .map_err(io::Error::other)?;
        let mut pixels = resvg::tiny_skia::Pixmap::new(256, 256)
            .ok_or_else(|| io::Error::other("256-pixel buffer"))?;
        let scale = 256. / tree.size().width();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(scale, scale),
            &mut pixels.as_mut(),
        );
        pixels.encode_png().map_err(io::Error::other)
    }
}

pub fn mark(color: u32, width: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            for layer in (0..3).rev() {
                let start = bounds.origin + point(px(0.), px(layer as f32 * width * 0.24));
                let mut path = PathBuilder::fill();
                path.move_to(start + point(px(0.), px(width * 0.23)));
                path.line_to(start + point(px(width * 0.5), px(0.)));
                path.line_to(start + point(px(width), px(width * 0.23)));
                path.line_to(start + point(px(width * 0.5), px(width * 0.46)));
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(
                        path,
                        gpui::Hsla::from(rgb(color)).opacity(1.0 - layer as f32 * 0.19),
                    );
                }
            }
        },
    )
    .size(px(width))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_original_avatar_variants_export_transparent_pngs() {
        for shape in 0..Avatar::shapes().len() {
            for color in 0..Avatar::colors().count() {
                let data = Avatar {
                    shape,
                    color,
                    tone: 0,
                }
                .png()
                .expect("bundled SVG must render");
                let image = resvg::tiny_skia::Pixmap::decode_png(&data).unwrap();
                assert_eq!((image.width(), image.height()), (256, 256));
                assert_eq!(image.pixel(0, 0).unwrap().alpha(), 0);
                assert_eq!(image.pixel(128, 128).unwrap().alpha(), 255);
            }
        }
    }
}
