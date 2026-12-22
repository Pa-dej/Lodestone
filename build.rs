fn main() {
    println!("cargo:rerun-if-changed=assets/lodestone.svg");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_icon();
    }
}

#[cfg(windows)]
fn embed_icon() {
    use ico::{IconDir, IconDirEntry, IconImage, ResourceType};
    use resvg::{tiny_skia, usvg};
    use std::{fs, path::PathBuf};

    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let svg = usvg::Tree::from_data(include_bytes!("assets/lodestone.svg"), &Default::default())
        .expect("Invalid application icon");
    let mut icons = IconDir::new(ResourceType::Icon);
    for size in [16, 20, 24, 32, 40, 48, 64, 96, 128, 256] {
        let mut pixmap = tiny_skia::Pixmap::new(size, size).unwrap();
        let scale = size as f32 / svg.size().width();
        resvg::render(
            &svg,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        let rgba = pixmap
            .pixels()
            .iter()
            .flat_map(|pixel| {
                let color = pixel.demultiply();
                [color.red(), color.green(), color.blue(), color.alpha()]
            })
            .collect();
        let image = IconImage::from_rgba_data(size, size, rgba);
        icons.add_entry(IconDirEntry::encode(&image).unwrap());
    }
    let icon = out.join("lodestone.ico");
    icons.write(fs::File::create(&icon).unwrap()).unwrap();
    let rc = out.join("lodestone.rc");
    fs::write(
        &rc,
        format!(
            "1 ICON \"{}\"\n",
            icon.display().to_string().replace('\\', "/")
        ),
    )
    .unwrap();
    embed_resource::compile(rc, embed_resource::NONE)
        .manifest_required()
        .expect("Failed to embed Windows icon");
}
