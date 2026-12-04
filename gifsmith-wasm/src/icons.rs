/// Inline SVG icons matching Gifsmith's iconography (BrandMark + Lucide strokes).

pub fn brand_mark(size: u32) -> String {
    format!(
        r##"<svg width="{size}" height="{size}" viewBox="0 0 40 40" fill="none" xmlns="http://www.w3.org/2000/svg" aria-hidden="true">
  <defs><linearGradient id="gs-mark-bg" x1="0" y1="0" x2="40" y2="40" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#A99BFF"/><stop offset="0.5" stop-color="#6A57FF"/><stop offset="1" stop-color="#4A36F0"/></linearGradient></defs>
  <rect width="40" height="40" rx="9.6" fill="url(#gs-mark-bg)"/>
  <rect x="7" y="13.4" width="12" height="13.2" rx="3.2" fill="#FFFFFF" fill-opacity="0.22"/>
  <rect x="11" y="12.2" width="13.8" height="15.6" rx="3.6" fill="#FFFFFF" fill-opacity="0.45"/>
  <rect x="16.2" y="10.8" width="16.8" height="18.4" rx="4.2" fill="#FFFFFF"/>
  <path d="M22.6 16.6 L27.8 20 L22.6 23.4 Z" fill="#5A47FA" stroke="#5A47FA" stroke-width="1.4" stroke-linejoin="round"/>
</svg>"##
    )
}

fn svg(size: u32, class: &str, body: &str) -> String {
    let cls = if class.is_empty() {
        String::new()
    } else {
        format!(r#" class="{class}""#)
    };
    format!(
        r#"<svg width="{size}" height="{size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"{cls} aria-hidden="true">{body}</svg>"#
    )
}

pub fn plus(size: u32) -> String {
    svg(size, "", r#"<path d="M5 12h14"/><path d="M12 5v14"/>"#)
}

pub fn file_image(size: u32) -> String {
    svg(
        size,
        "",
        r#"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><circle cx="10" cy="12" r="2"/><path d="m20 17-1.296-1.296a2.41 2.41 0 0 0-3.408 0L9 22"/>"#,
    )
}

pub fn folder_plus(size: u32) -> String {
    svg(
        size,
        "",
        r#"<path d="M12 10v6"/><path d="M9 13h6"/><path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/>"#,
    )
}

pub fn folder_open(size: u32) -> String {
    svg(
        size,
        "",
        r#"<path d="m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2"/>"#,
    )
}

pub fn film(size: u32) -> String {
    svg(
        size,
        "",
        r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M7 3v18"/><path d="M3 7.5h4"/><path d="M3 12h18"/><path d="M3 16.5h4"/><path d="M17 3v18"/><path d="M17 7.5h4"/><path d="M17 16.5h4"/>"#,
    )
}

pub fn trash(size: u32) -> String {
    svg(
        size,
        "",
        r#"<path d="M3 6h18"/><path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6"/><path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2"/>"#,
    )
}

pub fn play_filled(size: u32) -> String {
    format!(
        r#"<svg width="{size}" height="{size}" viewBox="0 0 24 24" fill="currentColor" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polygon points="6 3 20 12 6 21 6 3"/></svg>"#
    )
}

pub fn pause_filled(size: u32) -> String {
    format!(
        r#"<svg width="{size}" height="{size}" viewBox="0 0 24 24" fill="currentColor" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="14" y="4" width="4" height="16" rx="1"/><rect x="6" y="4" width="4" height="16" rx="1"/></svg>"#
    )
}

pub fn arrow_right(size: u32) -> String {
    svg(size, "", r#"<path d="M5 12h14"/><path d="m12 5 7 7-7 7"/>"#)
}

pub fn arrow_left(size: u32) -> String {
    svg(size, "", r#"<path d="m12 19-7-7 7-7"/><path d="M19 12H5"/>"#)
}

pub fn repeat2(size: u32) -> String {
    svg(
        size,
        "",
        r#"<path d="m2 9 3-3 3 3"/><path d="M13 18H7a2 2 0 0 1-2-2V6"/><path d="m22 15-3 3-3-3"/><path d="M11 6h6a2 2 0 0 1 2 2v10"/>"#,
    )
}

pub fn scissors(size: u32) -> String {
    svg(
        size,
        "",
        r#"<circle cx="6" cy="6" r="3"/><path d="M8.12 8.12 12 12"/><path d="M20 4 8.12 15.88"/><circle cx="6" cy="18" r="3"/><path d="M14.8 14.8 20 20"/>"#,
    )
}

pub fn crop(size: u32) -> String {
    svg(
        size,
        "",
        r#"<path d="M6 2v14a2 2 0 0 0 2 2h14"/><path d="M18 22V8a2 2 0 0 0-2-2H2"/>"#,
    )
}

pub fn rotate_ccw(size: u32) -> String {
    svg(
        size,
        "",
        r#"<path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/>"#,
    )
}

pub fn check(size: u32) -> String {
    svg(size, "", r#"<path d="M20 6 9 17l-5-5"/>"#)
}

pub fn download(size: u32) -> String {
    svg(
        size,
        "",
        r#"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" x2="12" y1="15" y2="3"/>"#,
    )
}

pub fn external_link(size: u32) -> String {
    svg(
        size,
        "",
        r#"<path d="M15 3h6v6"/><path d="M10 14 21 3"/><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/>"#,
    )
}

pub fn loader_spin(size: u32) -> String {
    svg(size, "spin", r#"<path d="M21 12a9 9 0 1 1-6.219-8.56"/>"#)
}

pub fn x_mark(size: u32) -> String {
    svg(size, "", r#"<path d="M18 6 6 18"/><path d="m6 6 12 12"/>"#)
}

pub fn check_circle(size: u32) -> String {
    svg(
        size,
        "",
        r#"<circle cx="12" cy="12" r="10"/><path d="m9 12 2 2 4-4"/>"#,
    )
}

pub fn alert_circle(size: u32) -> String {
    svg(
        size,
        "",
        r#"<circle cx="12" cy="12" r="10"/><line x1="12" x2="12" y1="8" y2="12"/><line x1="12" x2="12.01" y1="16" y2="16"/>"#,
    )
}

pub fn info(size: u32) -> String {
    svg(
        size,
        "",
        r#"<circle cx="12" cy="12" r="10"/><path d="M12 16v-4"/><path d="M12 8h.01"/>"#,
    )
}

pub fn captions(size: u32) -> String {
    svg(
        size,
        "",
        r#"<rect width="18" height="14" x="3" y="5" rx="2" ry="2"/><path d="M7 15h4M15 15h2M7 11h2M13 11h4"/>"#,
    )
}

pub fn infinity(size: u32) -> String {
    svg(
        size,
        "",
        r#"<path d="M12 12c-2-2.67-4-4-6-4a4 4 0 1 0 0 8c2 0 4-1.33 6-4Zm0 0c2 2.67 4 4 6 4a4 4 0 0 0 0-8c-2 0-4 1.33-6 4Z"/>"#,
    )
}

pub fn chevron_down(size: u32) -> String {
    svg(size, "", r#"<path d="m6 9 6 6 6-6"/>"#)
}

pub fn alert_triangle(size: u32) -> String {
    svg(
        size,
        "",
        r#"<path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"/><path d="M12 9v4"/><path d="M12 17h.01"/>"#,
    )
}
