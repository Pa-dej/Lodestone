use crate::theme::Tone;
use gpui::{App, Div, FontWeight, SharedString, div, prelude::*, px};
use std::{
    borrow::Cow,
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
};

const SOLID_DIR: &str = "classic/solid";
pub const PACK_ENV: &str = "KIT_UI_FONT_AWESOME_DIR";
pub const FONT_FILE: &str = "fa-solid-900.ttf";
pub const MAP_FILE: &str = "icons_map.txt";

#[derive(Clone, Copy)]
pub struct Symbol(&'static str, &'static str);

pub const PALETTE: Symbol = Symbol("palette", "◐");
pub const SUN: Symbol = Symbol("sun", "☀");
pub const MOON: Symbol = Symbol("moon", "☾");
pub const LEFT: Symbol = Symbol("arrow-left", "←");
pub const RIGHT: Symbol = Symbol("arrow-right", "→");
pub const DOWN: Symbol = Symbol("chevron-down", "↓");
pub const PLUS: Symbol = Symbol("plus-large", "+");
pub const CLOSE: Symbol = Symbol("xmark", "×");
pub const CHECK: Symbol = Symbol("check", "✓");
pub const SAVE: Symbol = Symbol("floppy-disk", "✓");
pub const SEARCH: Symbol = Symbol("magnifying-glass", "⌕");
pub const MORE: Symbol = Symbol("ellipsis", "···");
pub const COPY: Symbol = Symbol("copy", "⧉");
pub const DOWNLOAD: Symbol = Symbol("download", "↓");
pub const SHUFFLE: Symbol = Symbol("shuffle", "↻");

impl Symbol {
    pub fn render(self, pack: Option<&IconPack>, size: f32) -> Div {
        if let Some(pack) = pack
            && let Some(glyph) = pack.lookup(self.0)
        {
            return pack.render(glyph, size);
        }
        div()
            .flex_shrink_0()
            .text_size(px(size))
            .line_height(px(size + 4.))
            .child(self.1)
    }

    pub const fn new(name: &'static str, fallback: &'static str) -> Self {
        Self(name, fallback)
    }

    pub fn tone(tone: Tone) -> Self {
        match tone {
            Tone::Success => Self("circle-check", "✓"),
            Tone::Warning => Self("triangle-exclamation", "!"),
            Tone::Danger => Self("circle-xmark", "×"),
            Tone::Info => Self("circle-info", "i"),
        }
    }
}

pub struct NamedGlyph {
    pub name: String,
    pub glyph: char,
}

pub struct IconPack {
    family: SharedString,
    names: Vec<NamedGlyph>,
    glyph_count: usize,
}

impl IconPack {
    pub fn load(cx: &App) -> Result<Self, String> {
        let directory = find_pack()?;
        let read_error = |file| format!("Не удалось прочитать {}.", directory.join(file).display());
        let data = fs::read(directory.join(FONT_FILE)).map_err(|_| read_error(FONT_FILE))?;
        let map = fs::read_to_string(directory.join(MAP_FILE)).map_err(|_| read_error(MAP_FILE))?;
        let face = ttf_parser::Face::parse(&data, 0).map_err(|_| "Файл шрифта повреждён.")?;
        let mut candidates = Vec::new();
        for id in [
            ttf_parser::name_id::FAMILY,
            ttf_parser::name_id::TYPOGRAPHIC_FAMILY,
        ] {
            candidates.extend(
                face.names()
                    .into_iter()
                    .filter(|name| name.name_id == id)
                    .filter_map(|name| name.to_string()),
            );
        }
        let names = parse_map(&map)?;
        if let Some(entry) = names
            .iter()
            .find(|entry| face.glyph_index(entry.glyph).is_none())
        {
            return Err(format!(
                "Шрифт и таблица имён не совпадают. Глиф «{}» отсутствует в TTF.",
                entry.name
            ));
        }
        let glyph_count = names
            .iter()
            .map(|entry| entry.glyph)
            .collect::<HashSet<_>>()
            .len();
        let system = cx.text_system();
        system
            .add_fonts(vec![Cow::Owned(data)])
            .map_err(|error| format!("Не удалось загрузить шрифт в GPUI. {error}"))?;
        let families = system.all_font_names();
        let family = candidates
            .into_iter()
            .find(|family| families.contains(family))
            .ok_or("GPUI не нашёл семейство загруженного шрифта.")?;
        Ok(Self {
            family: family.into(),
            names,
            glyph_count,
        })
    }

    pub fn search(&self, input: &str) -> Vec<&NamedGlyph> {
        let input = input.to_ascii_lowercase();
        let query = Query::new(&input);
        self.names
            .iter()
            .filter(|entry| query.matches(entry))
            .collect()
    }

    pub fn name_count(&self) -> usize {
        self.names.len()
    }
    pub fn glyph_count(&self) -> usize {
        self.glyph_count
    }

    fn lookup(&self, name: &str) -> Option<char> {
        self.names
            .binary_search_by(|entry| entry.name.as_str().cmp(name))
            .ok()
            .map(|index| self.names[index].glyph)
    }

    pub fn render(&self, glyph: char, size: f32) -> Div {
        div()
            .flex_shrink_0()
            .font_family(self.family.clone())
            .font_weight(FontWeight::BLACK)
            .text_size(px(size))
            .line_height(px(size + 4.))
            .child(glyph.to_string())
    }
}

fn find_pack() -> Result<PathBuf, String> {
    if let Some(directory) = env::var_os(PACK_ENV).filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(directory));
    }
    for origin in [env::current_exe(), env::current_dir()]
        .into_iter()
        .flatten()
    {
        for ancestor in origin.ancestors() {
            if let Some(directory) = pack_in(&ancestor.join("font-awesome"))? {
                return Ok(directory);
            }
        }
    }
    Err("Папка Font Awesome не найдена.".into())
}

fn pack_in(root: &Path) -> Result<Option<PathBuf>, String> {
    let has_files = |path: &Path| path.join(FONT_FILE).is_file() && path.join(MAP_FILE).is_file();
    let mut kits = fs::read_dir(root.join("kits"))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path().join(SOLID_DIR))
        .filter(|path| has_files(path));
    if let Some(kit) = kits.next() {
        if kits.next().is_some() {
            return Err(format!(
                "В {} найдено несколько комплектов Font Awesome.",
                root.display()
            ));
        }
        return Ok(Some(kit));
    }
    let directory = root.join(SOLID_DIR);
    Ok(has_files(&directory).then_some(directory))
}

fn parse_map(map: &str) -> Result<Vec<NamedGlyph>, String> {
    let mut names = Vec::new();
    for (line_number, line) in map.trim_start_matches('\u{feff}').lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let mut columns = line.split_whitespace();
        let name = columns.next().unwrap();
        let glyph = columns
            .next()
            .and_then(|column| column.strip_prefix("U+"))
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .and_then(char::from_u32)
            .ok_or_else(|| {
                format!(
                    "Некорректный код в строке {} файла {MAP_FILE}.",
                    line_number + 1
                )
            })?;
        names.push(NamedGlyph {
            name: name.to_owned(),
            glyph,
        });
    }
    names.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    if names.is_empty() || names.windows(2).any(|pair| pair[0].name == pair[1].name) {
        return Err(format!(
            "В {MAP_FILE} нет имён иконок или есть дубликаты имён."
        ));
    }
    Ok(names)
}

struct Query<'a> {
    terms: Vec<&'a str>,
    code: Option<u32>,
    explicit_code: bool,
}

impl<'a> Query<'a> {
    fn new(query: &'a str) -> Self {
        let query = query.trim();
        let code = query
            .strip_prefix("u+")
            .or_else(|| query.strip_prefix("0x"))
            .or_else(|| {
                query
                    .strip_prefix("\\u{")
                    .and_then(|code| code.strip_suffix('}'))
            });
        let bare = (4..=6).contains(&query.len()).then_some(query);
        Self {
            terms: query
                .split(|ch: char| ch.is_whitespace() || ch == '_')
                .filter(|term| !term.is_empty())
                .collect(),
            code: code
                .or(bare)
                .and_then(|hex| u32::from_str_radix(hex, 16).ok()),
            explicit_code: code.is_some(),
        }
    }

    fn matches(&self, entry: &NamedGlyph) -> bool {
        self.code == Some(u32::from(entry.glyph))
            || (!self.explicit_code && self.terms.iter().all(|term| entry.name.contains(term)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_nested_kit_before_the_legacy_directory() {
        let root = tempfile::tempdir().unwrap();
        let legacy = root.path().join(SOLID_DIR);
        let kit = root.path().join("kits/example-id").join(SOLID_DIR);
        for directory in [&legacy, &kit] {
            fs::create_dir_all(directory).unwrap();
            fs::write(directory.join(FONT_FILE), b"").unwrap();
        }
        fs::write(legacy.join(MAP_FILE), b"").unwrap();
        assert_eq!(pack_in(root.path()).unwrap(), Some(legacy));
        fs::write(kit.join(MAP_FILE), b"").unwrap();
        assert_eq!(pack_in(root.path()).unwrap(), Some(kit));
    }

    #[test]
    fn icon_aliases_support_name_and_unicode_search() {
        let entries =
            parse_map("\u{feff}user-circle U+F2BD -> v\ncircle-user U+F2BD -> v\nplus U+2B -> v")
                .unwrap();
        for search in ["u+f2bd", "f2bd", "0xf2bd", "\\u{f2bd}", "user circle"] {
            let query = Query::new(search);
            assert_eq!(
                entries.iter().filter(|entry| query.matches(entry)).count(),
                2,
                "{search}"
            );
        }
        assert_eq!(
            entries
                .iter()
                .filter(|entry| Query::new("u+2b").matches(entry))
                .count(),
            1
        );
        assert!(parse_map("bad U+D800").is_err());
    }
}
