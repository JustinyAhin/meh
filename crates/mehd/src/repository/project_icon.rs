use crate::{
    adapter::skills::leads_inside,
    icon_drawing::{Drawn, Found, LARGEST_SVG, draw_upload},
    packs::stays_inside,
};
use std::{
    collections::BTreeSet,
    fs::{File, OpenOptions, read_dir},
    io::Read as _,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const LARGEST_REPO_ICON: u64 = LARGEST_SVG as u64;
const LARGEST_HTML: u64 = 64 * 1024;
const MOST_CANDIDATES: usize = 48;
const MOST_CHILDREN: usize = 24;
const GOOD_SIDE: u32 = 32;

const WEB_DIRS: &[&str] = &[
    "",
    "public",
    "static",
    "assets",
    "app",
    "src/app",
    "web/public",
    "web/site/public",
    "site/public",
    "frontend/public",
    "client/public",
    "docs/public",
];

const WEB_FILES: &[&str] = &[
    "favicon.svg",
    "icon.svg",
    "apple-touch-icon.png",
    "icon.png",
    "favicon.png",
    "favicon-96x96.png",
    "favicon-64x64.png",
    "favicon-32x32.png",
    "favicon.ico",
];

const HTML_FILES: &[&str] = &[
    "index.html",
    "public/index.html",
    "web/index.html",
    "frontend/index.html",
    "client/index.html",
];

const NATIVE_FILES: &[&str] = &[
    "src-tauri/icons/128x128.png",
    "src-tauri/icons/icon.png",
    "icons/128.png",
    "icons/icon.png",
    "icons/app.png",
    "build/icon.png",
    "resources/icon.png",
    "android/app/src/main/res/mipmap-xxxhdpi/ic_launcher.png",
    "android/app/src/main/res/mipmap-xxhdpi/ic_launcher.png",
    "android/app/src/main/res/mipmap-xhdpi/ic_launcher.png",
    "android/app/src/main/res/mipmap-hdpi/ic_launcher.png",
];

pub fn find_in_repo(root: &Path, within: Duration) -> Option<Drawn> {
    let deadline = Instant::now() + within;
    let mut tried = BTreeSet::new();
    let mut remaining = MOST_CANDIDATES;
    if let Some(drawn) = search_tier(
        root,
        web_candidates(root),
        &mut tried,
        &mut remaining,
        deadline,
    ) {
        return Some(drawn);
    }
    if Instant::now() >= deadline {
        return None;
    }
    if let Some(drawn) = search_tier(
        root,
        html_candidates(root, deadline),
        &mut tried,
        &mut remaining,
        deadline,
    ) {
        return Some(drawn);
    }
    if Instant::now() >= deadline {
        return None;
    }
    search_tier(
        root,
        native_candidates(root),
        &mut tried,
        &mut remaining,
        deadline,
    )
}

fn search_tier(
    root: &Path,
    paths: Vec<String>,
    tried: &mut BTreeSet<PathBuf>,
    remaining: &mut usize,
    deadline: Instant,
) -> Option<Drawn> {
    let mut best: Option<Found> = None;
    for path in paths {
        if *remaining == 0 || Instant::now() >= deadline {
            break;
        }
        let Some(place) = place(root, &path) else {
            continue;
        };
        if !tried.insert(place.clone()) {
            continue;
        }
        *remaining -= 1;
        let Some(bytes) = read_regular(&place, LARGEST_REPO_ICON) else {
            continue;
        };
        let Ok(found) = draw_upload(&bytes) else {
            continue;
        };
        let is_better = best.as_ref().is_none_or(|cur| found.side > cur.side);
        if is_better {
            best = Some(found);
        }
        if best.as_ref().is_some_and(|cur| cur.side >= GOOD_SIDE) {
            break;
        }
    }
    best.map(|found| found.drawn)
}

fn web_candidates(root: &Path) -> Vec<String> {
    let mut dirs: Vec<String> = WEB_DIRS.iter().map(|d| (*d).to_owned()).collect();
    for app in child_dirs(root, "apps") {
        dirs.push(format!("apps/{app}/public"));
    }
    let mut out = Vec::new();
    for dir in dirs {
        for file in WEB_FILES {
            if dir.is_empty() {
                out.push((*file).to_owned());
            } else {
                out.push(format!("{dir}/{file}"));
            }
        }
    }
    out
}

fn html_candidates(root: &Path, deadline: Instant) -> Vec<String> {
    let mut out = Vec::new();
    for html_path in HTML_FILES {
        if Instant::now() >= deadline {
            break;
        }
        let Some(file) = place(root, html_path) else {
            continue;
        };
        let Some(bytes) = read_regular(&file, LARGEST_HTML) else {
            continue;
        };
        let html = String::from_utf8_lossy(&bytes);
        let dir = html_path.rsplit_once('/').map_or("", |(parent, _)| parent);
        for href in html_icon_hrefs(&html) {
            out.extend(resolve_local_href(dir, &href));
        }
    }
    out
}

fn native_candidates(root: &Path) -> Vec<String> {
    let mut out: Vec<String> = NATIVE_FILES.iter().map(|p| (*p).to_owned()).collect();
    for krate in child_dirs(root, "crates") {
        out.push(format!("crates/{krate}/icons/128.png"));
        out.push(format!("crates/{krate}/icons/icon.png"));
    }
    for app in child_dirs(root, "ios") {
        let set_dir = format!("ios/{app}/Assets.xcassets/AppIcon.appiconset");
        let mut pngs = child_files(root, &set_dir, ".png");
        pngs.sort();
        pngs.reverse();
        for name in pngs.into_iter().take(4) {
            out.push(format!("{set_dir}/{name}"));
        }
    }
    out
}

fn child_dirs(root: &Path, parent: &str) -> Vec<String> {
    let Some(dir) = place(root, parent) else {
        return vec![];
    };
    let Ok(entries) = read_dir(dir) else {
        return vec![];
    };
    let mut names = Vec::new();
    for entry in entries.flatten().take(MOST_CHILDREN) {
        if entry.file_type().is_ok_and(|t| t.is_dir())
            && let Ok(name) = entry.file_name().into_string()
            && !name.starts_with('.')
        {
            names.push(name);
        }
    }
    names.sort();
    names
}

fn child_files(root: &Path, parent: &str, suffix: &str) -> Vec<String> {
    let Some(dir) = place(root, parent) else {
        return vec![];
    };
    let Ok(entries) = read_dir(dir) else {
        return vec![];
    };
    let mut names = Vec::new();
    for entry in entries.flatten().take(MOST_CHILDREN) {
        if entry.file_type().is_ok_and(|t| t.is_file())
            && let Ok(name) = entry.file_name().into_string()
            && name.to_ascii_lowercase().ends_with(suffix)
        {
            names.push(name);
        }
    }
    names
}

fn place(root: &Path, path: &str) -> Option<PathBuf> {
    if path.is_empty() {
        return Some(root.to_owned());
    }
    stays_inside(path).then(|| leads_inside(root, path))?
}

fn open_nonblocking(path: &Path) -> Option<File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        OpenOptions::new()
            .read(true)
            .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32)
            .open(path)
            .ok()
    }
    #[cfg(not(unix))]
    {
        let meta = std::fs::metadata(path).ok()?;
        if !meta.is_file() {
            return None;
        }
        OpenOptions::new().read(true).open(path).ok()
    }
}

fn read_regular(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let file = open_nonblocking(path)?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

fn resolve_local_href(html_dir: &str, raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with("//")
        || trimmed.contains("://")
        || trimmed.starts_with("data:")
        || trimmed.starts_with("javascript:")
        || trimmed.starts_with('#')
    {
        return vec![];
    }
    let Some(clean) = trimmed.split(['?', '#']).next().map(str::trim) else {
        return vec![];
    };
    if clean.is_empty() {
        return vec![];
    }
    let mut candidates = Vec::new();
    if let Some(from_root) = clean.strip_prefix('/') {
        if html_dir.is_empty() {
            candidates.push(format!("public/{from_root}"));
            candidates.push(from_root.to_owned());
        } else {
            candidates.push(format!("{html_dir}/{from_root}"));
            candidates.push(from_root.to_owned());
        }
    } else if html_dir.is_empty() {
        candidates.push(clean.to_owned());
    } else {
        candidates.push(format!("{html_dir}/{clean}"));
    }
    candidates
        .into_iter()
        .map(|rel| rel.trim_start_matches("./").to_owned())
        .filter(|rel| stays_inside(rel))
        .collect()
}

fn html_icon_hrefs(html: &str) -> Vec<String> {
    let mut found = Vec::new();
    let lower = html.to_ascii_lowercase();
    let mut at = 0;
    while let Some(offset) = lower[at..].find("<link") {
        let start = at + offset;
        let Some(end_offset) = html[start..].find('>') else {
            break;
        };
        let tag = &html[start..=start + end_offset];
        at = start + end_offset + 1;
        if let Some(rel) = attr_value(tag, "rel") {
            let is_icon = rel.split_ascii_whitespace().any(|w| {
                w.eq_ignore_ascii_case("icon")
                    || w.eq_ignore_ascii_case("apple-touch-icon")
                    || w.eq_ignore_ascii_case("apple-touch-icon-precomposed")
            });
            if is_icon && let Some(href) = attr_value(tag, "href") {
                found.push(href);
                if found.len() >= 8 {
                    break;
                }
            }
        }
    }
    found
}

fn attr_value(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut pos = 0;
    while let Some(offset) = lower[pos..].find(name) {
        let start = pos + offset;
        let before_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
        let after = start + name.len();
        pos = after;
        if !before_ok {
            continue;
        }
        let rest = tag[after..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim_start();
        let value = if let Some(inner) = rest.strip_prefix('"') {
            inner.split('"').next()?
        } else if let Some(inner) = rest.strip_prefix('\'') {
            inner.split('\'').next()?
        } else {
            rest.split(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
                .next()?
        };
        return Some(value.to_owned());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::temp_dir::TempDir;
    use std::fs;

    const RED_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="3" y="3" width="18" height="18" rx="4" fill="#dc281e"/></svg>"##;
    const BLUE_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="3" y="3" width="18" height="18" rx="4" fill="#2563eb"/></svg>"##;

    fn scan(root: &Path) -> Option<Drawn> {
        find_in_repo(root, Duration::from_secs(2))
    }

    #[test]
    fn finds_web_favicon_before_native_icons() {
        let dir = TempDir::new().unwrap();
        fs::create_dir_all(dir.join("public")).unwrap();
        fs::create_dir_all(dir.join("icons")).unwrap();
        fs::write(dir.join("public/favicon.svg"), RED_SVG).unwrap();
        fs::write(dir.join("icons/icon.png"), b"not-a-png").unwrap();
        let found = scan(&dir).unwrap();
        assert!(!found.png.0.is_empty());
    }

    #[test]
    fn finds_html_linked_local_icon_and_ignores_external_or_escaping_hrefs() {
        let dir = TempDir::new().unwrap();
        fs::create_dir_all(dir.join("public/brand")).unwrap();
        fs::write(
            dir.join("index.html"),
            r#"<html><head>
                <link rel="icon" href="https://example.com/icon.png">
                <link rel="icon" href="../../etc/passwd">
                <link rel="icon" href="/brand/mark.svg?v=2">
            </head></html>"#,
        )
        .unwrap();
        fs::write(dir.join("public/brand/mark.svg"), BLUE_SVG).unwrap();
        assert!(scan(&dir).is_some());
    }

    #[test]
    fn finds_crate_app_icon_when_no_web_favicon_exists() {
        let dir = TempDir::new().unwrap();
        fs::create_dir_all(dir.join("crates/my-app/icons")).unwrap();
        let img = image::RgbaImage::from_fn(64, 64, |x, y| {
            if (16..48).contains(&x) && (16..48).contains(&y) {
                image::Rgba([40, 120, 220, 255])
            } else {
                image::Rgba([0, 0, 0, 0])
            }
        });
        img.save(dir.join("crates/my-app/icons/128.png")).unwrap();
        assert!(scan(&dir).is_some());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlink_escaping_repo_root() {
        let outside = TempDir::new().unwrap();
        let secret = outside.join("secret.svg");
        fs::write(&secret, RED_SVG).unwrap();

        let repo = TempDir::new().unwrap();
        std::os::unix::fs::symlink(&secret, repo.join("favicon.svg")).unwrap();
        assert!(scan(&repo).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn skips_named_pipe_without_blocking() {
        let repo = TempDir::new().unwrap();
        let pipe = repo.join("favicon.png");
        let status = std::process::Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap();
        assert!(status.success());
        fs::create_dir_all(repo.join("public")).unwrap();
        fs::write(repo.join("public/favicon.svg"), RED_SVG).unwrap();
        assert!(scan(&repo).is_some());
    }
}
