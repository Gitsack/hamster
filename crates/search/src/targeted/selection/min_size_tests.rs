use super::automation::picks::Library;

const MB: i64 = 1 << 20;

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn a_minimum_applies_to_its_own_resolution() {
    let library = Library::new().await;
    let small = ("North.Harbor.2026.1080p.WEBRip.x265-GRP", 2706 * MB);
    let large = ("North.Harbor.2026.1080p.WEB-DL.H.264-GRP", 6000 * MB);
    let tiny_uhd = ("North.Harbor.2026.2160p.WEB-DL.x265-GRP", 5000 * MB);
    library.expect(&[small, large], Some(0)).await;
    library
        .sql("UPDATE quality_profiles SET requirements=requirements||'{\"minSizesMb\":{\"1080p\":4000}}'")
        .await;
    library.expect(&[small, large], Some(1)).await;
    library.expect(&[small], None).await;
    library.expect(&[tiny_uhd, large], Some(0)).await;
    library
        .sql("UPDATE quality_profiles SET requirements=requirements||'{\"minSizesMb\":{\"1080p\":4000,\"2160p\":8000}}'")
        .await;
    library.expect(&[tiny_uhd, large], Some(1)).await;
}
