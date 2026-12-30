use super::picks::Library;

const MB: i64 = 1_000_000;
const SMALL: (&str, i64) = (
    "North.Harbor.2026.1080p.WEBRip.HEVC.10bit.AAC-GRP",
    2400 * MB,
);
const STREAM: (&str, i64) = ("North.Harbor.2026.1080p.WEB-DL.AAC.H.264-GRP", 6000 * MB);

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn a_low_bitrate_loses_within_its_quality_and_is_never_excluded() {
    let library = Library::new().await;
    // Without a runtime there is no estimate, and the ranking is what it was.
    library.expect(&[SMALL, STREAM], Some(0)).await;
    let best = library.best(&[SMALL]).await;
    assert_eq!(best["bitrate"]["missing"], "runtime");

    library.sql("UPDATE movies SET runtime=120").await;
    library.expect(&[SMALL, STREAM], Some(1)).await;
    library.expect(&[SMALL], Some(0)).await;
    let best = library.best(&[SMALL]).await;
    assert_eq!(best["bitrate"]["mbps"], 2.7);
    assert!(
        best["notes"][0]
            .as_str()
            .is_some_and(|note| note.starts_with("Low estimated bitrate")),
        "{best}"
    );
    // The order of the profile still comes first.
    let uhd = ("North.Harbor.2026.2160p.WEBRip.x265-GRP", 5000 * MB);
    library.expect(&[STREAM, uhd], Some(1)).await;

    // Animation needs less, and genres may be missing or malformed.
    library
        .sql("UPDATE movies SET genres='[\"Animation\",\"Family\"]'")
        .await;
    library.expect(&[SMALL, STREAM], Some(0)).await;
    for genres in ["NULL", "'{}'", "'null'"] {
        library
            .sql(&format!("UPDATE movies SET genres={genres}"))
            .await;
        library.expect(&[SMALL, STREAM], Some(1)).await;
    }
}
