use gpui::{Hsla, rgb};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Palette {
    pub mode: Mode,
    pub hue: i32,
    pub tint_background: bool,
    pub sync_background: bool,
    pub background_hue: i32,
    pub preset: usize,
    pub custom: Vec<u32>,
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            mode: Mode::System,
            hue: 222,
            tint_background: false,
            sync_background: true,
            background_hue: 222,
            preset: 0,
            custom: Vec::new(),
        }
    }
}

pub static PRESETS: LazyLock<Vec<(String, Vec<u32>)>> = LazyLock::new(|| {
    let source: Vec<(String, Vec<String>)> =
        serde_json::from_str(include_str!("../../assets/palettes.json"))
            .expect("valid bundled palettes");
    std::iter::once(("Стандартная".into(), Vec::new()))
        .chain(source.into_iter().map(|(name, colors)| {
            (
                name,
                colors
                    .iter()
                    .map(|hex| u32::from_str_radix(&hex[1..], 16).unwrap())
                    .collect(),
            )
        }))
        .collect()
});

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub dark: bool,
    pub surface: u32,
    pub panel: u32,
    pub raised: u32,
    pub inset: u32,
    pub ink: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub primary: u32,
    pub on_primary: u32,
    pub border: u32,
    pub edge: u32,
    pub accent_soft: u32,
    pub ring: u32,
    pub tones: [(u32, u32); 4],
}

#[derive(Clone, Copy, Debug)]
pub enum Tone {
    Success,
    Warning,
    Danger,
    Info,
}

impl Theme {
    pub fn new(settings: &Palette, system_dark: bool) -> Self {
        let dark = settings.mode == Mode::Dark || (settings.mode == Mode::System && system_dark);
        let mut theme = if dark {
            Self {
                dark,
                surface: 0x2b2a33,
                panel: 0x36353f,
                raised: 0x3e3d48,
                inset: 0x4b4a57,
                ink: 0xe6e1d8,
                text: 0xc9c4bd,
                muted: 0xa8a4aa,
                accent: 0x8fa6dc,
                primary: 0x7f97d3,
                on_primary: 0x1e2236,
                border: 0x4a4955,
                edge: 0x66657a,
                accent_soft: 0x414761,
                ring: 0x8fa6dc,
                tones: [
                    (0x9fc58a, 0x3c473f),
                    (0xe0b878, 0x4a4136),
                    (0xe8978a, 0x4d3c3f),
                    (0x92b3d6, 0x3d4455),
                ],
            }
        } else {
            Self {
                dark,
                surface: 0xebe2d6,
                panel: 0xf3ece2,
                raised: 0xe4dacd,
                inset: 0xd9cdbf,
                ink: 0x3d3b4a,
                text: 0x565466,
                muted: 0x686678,
                accent: 0x4a63a8,
                primary: 0x5470b4,
                on_primary: 0xf6f8fd,
                border: 0xd2c6b7,
                edge: 0xb3a596,
                accent_soft: 0xdde0e8,
                ring: 0x7a8fc7,
                tones: [
                    (0x466a38, 0xdfe5d3),
                    (0x86602a, 0xeddfc6),
                    (0xa2453a, 0xefd9d0),
                    (0x48627f, 0xdbe0e3),
                ],
            }
        };
        let colors = if settings.custom.len() >= 2 {
            &settings.custom[..]
        } else {
            PRESETS
                .get(settings.preset)
                .map(|(_, colors)| &colors[..])
                .unwrap_or(&[])
        };
        if !colors.is_empty() {
            let darkest = *colors
                .iter()
                .min_by(|a, b| luminance(**a).total_cmp(&luminance(**b)))
                .unwrap();
            let lightest = *colors
                .iter()
                .max_by(|a, b| luminance(**a).total_cmp(&luminance(**b)))
                .unwrap();
            let vivid = *colors
                .iter()
                .max_by(|a, b| hsv(**a).1.total_cmp(&hsv(**b).1))
                .unwrap();
            let (base, opposite) = if dark {
                (darkest, lightest)
            } else {
                (lightest, darkest)
            };
            theme.surface = mix(base, if dark { 0 } else { 0xffffff }, 0.18);
            theme.panel = mix(theme.surface, 0xffffff, if dark { 0.05 } else { 0.32 });
            theme.raised = mix(theme.surface, opposite, 0.09);
            theme.inset = mix(theme.surface, opposite, 0.15);
            theme.border = mix(theme.surface, opposite, 0.19);
            theme.edge = mix(theme.surface, opposite, 0.34);
            theme.ink = opposite;
            theme.text = mix(opposite, theme.surface, 0.14);
            theme.muted = mix(opposite, theme.surface, 0.27);
            theme.accent = vivid;
            theme.primary = vivid;
            theme.ring = vivid;
        }
        let delta = settings.hue.rem_euclid(360) - 222;
        if delta != 0 {
            for color in [&mut theme.accent, &mut theme.primary, &mut theme.ring] {
                let (hue, sat, val) = hsv(*color);
                *color = from_hsv(hue + delta as f32, sat, val);
            }
        }
        if settings.tint_background {
            let hue = if settings.sync_background {
                settings.hue
            } else {
                settings.background_hue
            };
            for color in [
                &mut theme.surface,
                &mut theme.panel,
                &mut theme.raised,
                &mut theme.inset,
                &mut theme.border,
                &mut theme.edge,
            ] {
                let (_, sat, val) = hsv(*color);
                *color = from_hsv(hue as f32, sat, val);
            }
        }
        if !colors.is_empty() || delta != 0 || settings.tint_background {
            for color in [
                &mut theme.ink,
                &mut theme.text,
                &mut theme.muted,
                &mut theme.accent,
            ] {
                *color = readable(*color, theme.panel);
            }
            theme.on_primary = readable(theme.on_primary, theme.primary);
            theme.accent_soft = mix(theme.panel, theme.accent, 0.18);
            for (ink, backdrop) in &mut theme.tones {
                *ink = readable(*ink, theme.panel);
                *backdrop = mix(theme.panel, *ink, 0.13);
            }
        }
        theme
    }

    pub fn swatches(self) -> [(&'static str, u32); 12] {
        [
            ("--surface", self.surface),
            ("--surface-2", self.raised),
            ("--text", self.ink),
            ("--text-2", self.text),
            ("--accent-strong", self.primary),
            ("--accent-soft", self.accent_soft),
            ("--success", self.tones[0].0),
            ("--warning", self.tones[1].0),
            ("--danger", self.tones[2].0),
            ("--info", self.tones[3].0),
            ("--border", self.border),
            ("--ring", self.ring),
        ]
    }

    pub fn tone(self, tone: Tone) -> (u32, u32) {
        self.tones[tone as usize]
    }

    pub fn color(self, tone: Tone) -> Hsla {
        rgb(self.tone(tone).0).into()
    }
}

pub fn parse_palette(input: &str) -> Option<Vec<u32>> {
    let input = if let Some((_, tail)) = input.trim().split_once("coolors.co/") {
        tail.split(['?', '/', '#']).next().unwrap_or_default()
    } else {
        input
    };
    let mut colors = Vec::new();
    for token in input
        .split(|ch: char| ch.is_whitespace() || ",;-[]()\"'".contains(ch))
        .filter(|s| !s.is_empty())
    {
        let hex = token.strip_prefix('#').unwrap_or(token);
        let value = u32::from_str_radix(hex, 16).ok()?;
        let rgb = match hex.len() {
            6 => value,
            3 if token.starts_with('#') => {
                (((value >> 8) & 15) * 17 << 16)
                    | (((value >> 4) & 15) * 17 << 8)
                    | ((value & 15) * 17)
            }
            _ => return None,
        };
        if colors.len() == 20 {
            return None;
        }
        colors.push(rgb);
    }
    (colors.len() >= 2).then_some(colors)
}

pub fn mix(from: u32, to: u32, amount: f32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |result, shift| {
        let a = ((from >> shift) & 255) as f32;
        let b = ((to >> shift) & 255) as f32;
        result | (((a + (b - a) * amount).round() as u32) << shift)
    })
}

fn luminance(rgb: u32) -> f32 {
    let channel = |shift: u32| {
        let v = ((rgb >> shift) & 255) as f32 / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

pub fn readable(color: u32, background: u32) -> u32 {
    let value = luminance(background);
    let contrast = |c| {
        let light = luminance(c);
        (light.max(value) + 0.05) / (light.min(value) + 0.05)
    };
    let target = if contrast(0) >= contrast(0xffffff) {
        0
    } else {
        0xffffff
    };
    (0..=20)
        .map(|i| mix(color, target, i as f32 / 20.))
        .find(|&c| contrast(c) >= 4.5)
        .unwrap_or(target)
}

pub(crate) fn hsv(rgb: u32) -> (f32, f32, f32) {
    let [r, g, b] = [16, 8, 0].map(|shift| ((rgb >> shift) & 255) as f32 / 255.);
    let max = r.max(g).max(b);
    let delta = max - r.min(g).min(b);
    let hue = if delta == 0. {
        0.
    } else if max == r {
        (g - b) / delta
    } else if max == g {
        2. + (b - r) / delta
    } else {
        4. + (r - g) / delta
    };
    (hue * 60., if max == 0. { 0. } else { delta / max }, max)
}

pub(crate) fn from_hsv(hue: f32, saturation: f32, value: f32) -> u32 {
    let h = hue.rem_euclid(360.) / 60.;
    let chroma = value * saturation;
    let x = chroma * (1. - (h % 2. - 1.).abs());
    let [r, g, b] = match h as u8 {
        0 => [chroma, x, 0.],
        1 => [x, chroma, 0.],
        2 => [0., chroma, x],
        3 => [0., x, chroma],
        4 => [x, 0., chroma],
        _ => [chroma, 0., x],
    }
    .map(|v| ((v + value - chroma) * 255.).round() as u32);
    (r << 16) | (g << 8) | b
}
