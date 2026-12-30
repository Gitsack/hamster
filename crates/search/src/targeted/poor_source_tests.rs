use super::selection::automation::picks::Library;

const MB: i64 = 1_000_000;
const WEB: (&str, i64) = ("North.Harbor.2026.1080p.WEBRip.x264-GRP", 5000 * MB);

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn a_poor_source_is_never_chosen_and_a_film_called_cam_is() {
    let library = Library::new().await;
    for poor in [
        "North.Harbor.2026.2160p.HDCAMRip.x264-GRP",
        "North.Harbor.2026.2160p.WEB-DL.HDTS",
        "North.Harbor.2026.2160p.TC.x264-GRP",
        "North.Harbor.2026.1080p.x264-HDTS.mkv",
        "North.Harbor.2026.CAM.2160p",
        "North.Harbor.CAM.2026.2160p.x264-GRP",
        "North.Harbor.TS.2026.2160p.x264-GRP",
        "North.Harbor.2026.2160p.WEB-DL.CAM.TC.x264-GRP",
    ] {
        library.expect(&[(poor, 2800 * MB), WEB], Some(1)).await;
        library.expect(&[(poor, 2800 * MB)], None).await;
    }
    // Chinese subtitles or a word next to a stated source say nothing about a cinema.
    for good in [
        "North.Harbor.2026.2160p.WEB-DL.TC.H.265-GRP",
        "North.Harbor.2026.2160p.BluRay.LINE.x265-GRP",
    ] {
        library.expect(&[WEB, (good, 9000 * MB)], Some(1)).await;
    }
    // Without a year only the library title tells the tag apart.
    let best = library
        .best(&[("North.Harbor.TC.1080p.x264-GRP", 2800 * MB)])
        .await;
    assert!(best.is_null(), "{best}");

    library.sql("UPDATE movies SET title='Cam',year=2018").await;
    let stream = ("Cam.2018.1080p.WEB-DL.H.264-GRP", 6000 * MB);
    let copy = ("Cam.2018.1080p.CAM.x264-GRP", 2800 * MB);
    library.expect(&[copy, stream], Some(1)).await;
    library.expect(&[copy], None).await;
    let squeezed = ("Cam.CAM.2018.2160p.x264-GRP", 2800 * MB);
    library.expect(&[squeezed, stream], Some(1)).await;

    library
        .sql("UPDATE movies SET title='The Harbor Cam'")
        .await;
    let film = ("The.Harbor.Cam.2018.1080p.WEB-DL.H.264-GRP", 6000 * MB);
    library.expect(&[film], Some(0)).await;
}
