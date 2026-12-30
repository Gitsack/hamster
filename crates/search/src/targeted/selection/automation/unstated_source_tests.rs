use super::picks::Library;

const MB: i64 = 1_000_000;

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn a_named_source_wins_within_its_quality_and_never_across() {
    let library = Library::new().await;
    // Better sound does not make up for a source that the name leaves out.
    let unstated = (
        "North.Harbor.2026.1080p.TrueHD.Atmos.7.1.x264-GRP",
        6000 * MB,
    );
    let web = ("North.Harbor.2026.1080p.WEBRip.x264-GRP", 5000 * MB);
    library.expect(&[unstated, web], Some(1)).await;
    library.expect(&[unstated], Some(0)).await;
    let best = library.best(&[unstated]).await;
    assert!(
        best["notes"][0]
            .as_str()
            .is_some_and(|note| note.starts_with("Source not stated")),
        "{best}"
    );
    // The order of the profile still comes first.
    let uhd = ("North.Harbor.2026.2160p.x265-GRP", 14000 * MB);
    library.expect(&[web, uhd], Some(1)).await;
    let hdtv = ("North.Harbor.2026.1080p.HDTV.x264-GRP", 6000 * MB);
    library.expect(&[hdtv, unstated], Some(1)).await;
}
