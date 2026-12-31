use playtime_tray::icons::{IDLE, LIMIT_REACHED, PROGRESS_BASE};

#[test]
fn tray_artwork_uses_the_same_coordinate_system() {
    for svg in [IDLE, PROGRESS_BASE, LIMIT_REACHED] {
        assert!(svg.contains(r#"viewBox="0 0 24 24""#));
    }
}

#[test]
fn progress_base_has_no_prefilled_arc() {
    // The live ring is drawn on top, so a baked-in arc would misreport playtime.
    assert!(PROGRESS_BASE.contains(r#"<circle cx="12" cy="12" r="10""#));
    assert!(!PROGRESS_BASE.contains("A10 10"));
}
