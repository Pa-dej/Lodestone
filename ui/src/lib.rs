#![doc = include_str!("../README.md")]

pub use gpui;
#[cfg(feature = "art")]
pub mod art;
#[cfg(feature = "charts")]
pub mod charts;
pub mod color_picker;
#[cfg(feature = "console")]
pub mod console;
pub mod feedback;
#[cfg(feature = "icons")]
pub mod icons;
pub mod input;
pub mod motion;
pub mod theme;
pub mod widgets;

gpui::actions!(kit, [TabNext, TabPrevious, Escape]);

pub const INTER_FONTS: [&[u8]; 2] = [
    include_bytes!("../../assets/InterKitUI-Regular.ttf"),
    include_bytes!("../../assets/InterKitUI-SemiBold.ttf"),
];
