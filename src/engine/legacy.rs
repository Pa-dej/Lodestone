#[cfg(not(test))]
use super::*;

// Chromium stores these two ASCII values as length-prefixed Latin-1 strings.
// Only read Lodestone's recent write-ahead logs. Never open the database for writing.
fn value<'a>(bytes: &'a [u8], key: &[u8]) -> Option<&'a str> {
    let pos = bytes.windows(key.len()).rposition(|w| w == key)?;
    let mut rest = &bytes[pos + key.len()..];
    let mut len = 0usize;
    for shift in (0..28).step_by(7) {
        let (&n, tail) = rest.split_first()?;
        rest = tail;
        len |= usize::from(n & 127) << shift;
        if n < 128 {
            return std::str::from_utf8(rest.get(..len)?.strip_prefix(&[1])?).ok();
        }
    }
    None
}

#[cfg(not(test))]
pub(super) fn import(settings: &mut AppSettings) {
    let Some(root) = env::var_os("LOCALAPPDATA") else {
        return;
    };
    let dir =
        PathBuf::from(root).join(r"dev.padej.lodestone\EBWebView\Default\Local Storage\leveldb");
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut logs: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension() == Some(OsStr::new("log"))
                && p.metadata().is_ok_and(|m| m.len() < 8_388_608)
        })
        .collect();
    logs.sort();
    for log in logs {
        let Ok(bytes) = fs::read(log) else { continue };
        if let Some(lang @ ("ru" | "en")) = value(&bytes, b"lodestone-language") {
            settings.language = lang.into();
        }
        if let Some(ids) = value(&bytes, b"lodestone-server-order")
            .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
        {
            if ids.iter().all(|id| Uuid::parse_str(id).is_ok()) {
                settings.order = ids
            }
        }
    }
}
#[test]
fn latest_setting_and_truncated_data() {
    assert_eq!(value(b"key\x03\x01enkey\x03\x01ru", b"key"), Some("ru"));
    assert_eq!(value(b"key\x83", b"key"), None);
}
