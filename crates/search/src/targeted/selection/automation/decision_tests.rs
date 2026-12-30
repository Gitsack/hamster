//! What Best match says about its choice, and that Automatic chooses the same.
use super::picks::Library;
use super::*;

const MB: i64 = 1_000_000;
const GOOD: &str = "INSERT INTO custom_formats(name,specifications,created_at)
 VALUES('Prefer WEB-DL','[{\"name\":\"n\",\"implementation\":\"contains\",\"value\":\"web-dl\",\"required\":true}]',now());
 INSERT INTO quality_profile_custom_formats(quality_profile_id,custom_format_id,score,created_at)
 SELECT p.id,f.id,200,now() FROM quality_profiles p,custom_formats f;";

/// Searches what the library last offered.
async fn preview(library: &Library, section: Section, episode: Option<Uuid>) -> Value {
    let pool = library.pool.clone();
    let table = match section {
        Section::Movies => "movies",
        _ => "tv_shows",
    };
    let id = sqlx::query_scalar(&format!("SELECT id FROM {table}"))
        .fetch_one(&pool)
        .await
        .unwrap();
    let route = Route {
        id,
        episode,
        number: None,
        requested: false,
    };
    let request = serde_json::from_value(json!({})).unwrap();
    let Ok((_, Json(found))) = run(
        pool.clone(),
        admin(&pool).await,
        section,
        route,
        request,
        false,
    )
    .await
    else {
        panic!("no preview")
    };
    found
}
async fn admin(pool: &PgPool) -> User {
    User {
        id: sqlx::query_scalar("SELECT id FROM users")
            .fetch_one(pool)
            .await
            .unwrap(),
        email: String::new(),
        full_name: None,
        is_admin: true,
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn best_match_names_what_decided_and_automatic_agrees() {
    const WEBRIP: &str = "North.Harbor.2026.1080p.WEBRip.AAC2.0.H.264-GRP";
    const WEBDL: &str = "North.Harbor.2026.1080p.WEB-DL.AAC2.0.H.264-GRP";
    const UHD: &str = "North.Harbor.2026.2160p.WEB-DL.AAC2.0.H.265-GRP";
    const BARE: &str = "North.Harbor.2026.1080p.AAC2.0.H.264-GRP";
    let library = Library::new().await;
    library.sql("UPDATE movies SET runtime=120").await;
    library.sql(GOOD).await;
    // 8 Mbps are 7,200 MB. The WEB-DL gains 200 points for its format.
    let normal = (WEBRIP, 7200 * MB);
    let same = "Same score as the next best.";
    for (offers, want, decision) in [
        (
            [normal, (WEBDL, 1350 * MB)],
            0,
            "The next best has a low estimated bitrate.",
        ),
        (
            [normal, (WEBDL, 3600 * MB)],
            1,
            "Preferred format Prefer WEB-DL (+200). That outweighs its low estimated bitrate.",
        ),
        // Half the usual bitrate costs what the format gives: the first in the list wins.
        ([normal, (WEBDL, 2250 * MB)], 0, same),
        ([(WEBDL, 2250 * MB), normal], 0, same),
        (
            [(WEBDL, 7200 * MB), (UHD, 900 * MB)],
            1,
            "Web 2160p ranks above Web 1080p in Good. That outweighs its low estimated bitrate.",
        ),
        (
            [(BARE, 7200 * MB), (WEBRIP, 900 * MB)],
            1,
            "It names its source. The next best does not. That outweighs its low estimated bitrate.",
        ),
    ] {
        library.expect(&offers, Some(want)).await;
        let text = preview(&library, Section::Movies, None).await["decision"].clone();
        assert!(
            text.as_str().unwrap().starts_with(decision),
            "{text} for {offers:?}"
        );
    }
    // Without a size there is no estimate. Automatic never takes such a release.
    let unknown = [normal, (WEBDL, 0)];
    library.best(&unknown).await;
    let found = preview(&library, Section::Movies, None).await;
    assert_eq!(found["release"]["bitrate"], json!({"missing":"size"}));
    assert_eq!(found["decision"], "Preferred format Prefer WEB-DL (+200).");
    assert_eq!(library.automatic(&unknown).await.as_deref(), Some(WEBRIP));
    // Alone, and next to one that never qualifies.
    let other = ("Another.Film.2026.1080p.WEB-DL.H.264-GRP", 7200 * MB);
    library.expect(&[other, (WEBRIP, 900 * MB)], Some(1)).await;
    let found = preview(&library, Section::Movies, None).await;
    assert_eq!(found["decision"], "The only release that qualifies.");
    assert_eq!(found["release"]["bitrate"]["low"], true);
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn episodes_use_their_own_runtime_and_packs_have_no_estimate() {
    const SMALL: &str = "Harbor.Lights.S01E02.1080p.WEBRip.10bit.AAC2.0.H.264-GRP";
    const NORMAL: &str = "Harbor.Lights.S01E02.1080p.WEBRip.AAC2.0.H.264-GRP";
    let library = Library::new().await;
    library.sql("CREATE TEMP TABLE seasons (LIKE public.seasons INCLUDING ALL);
        UPDATE movies SET requested=false;
        INSERT INTO quality_profiles(name,media_type,cutoff,items,requirements,created_at) SELECT 'Good shows','tv',cutoff,items,requirements,now() FROM quality_profiles;
        INSERT INTO tv_shows(title,quality_profile_id,runtime,requested,created_at) SELECT 'Harbor Lights',id,50,true,now() FROM quality_profiles WHERE media_type='tv';
        INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,runtime,air_date,requested,created_at)
        SELECT id,gen_random_uuid(),1,2,'Fog',25,'2026-01-02',true,now() FROM tv_shows;
        UPDATE app_settings SET value=jsonb_set(value::jsonb,'{rules,tvshows}',value::jsonb#>'{rules,movies}') WHERE key='searchAutomation'").await;
    let episode: Uuid = sqlx::query_scalar("SELECT id FROM episodes")
        .fetch_one(&library.pool)
        .await
        .unwrap();
    // 700 MB are 3.7 Mbps in 25 minutes and 1.9 Mbps in 50. The small one is 10-bit, which wins
    // by two points when neither has a low bitrate.
    let offers = [(SMALL, 700 * MB), (NORMAL, 2000 * MB)];
    for (change, want, missing) in [
        ("SELECT", 1, None),
        ("UPDATE tv_shows SET series_type='anime'", 0, None),
        ("UPDATE episodes SET runtime=0", 1, None),
        ("UPDATE tv_shows SET series_type='standard'", 1, None),
        ("UPDATE tv_shows SET runtime=NULL", 0, Some("runtime")),
    ] {
        library.sql(change).await;
        assert_eq!(
            library.automatic(&offers).await.as_deref(),
            Some(offers[want].0),
            "{change}"
        );
        for episode in [Some(episode), None] {
            let found = preview(&library, Section::Tvshows, episode).await;
            assert_eq!(found["release"]["title"], offers[want].0, "{change}");
            assert_eq!(
                found["release"]["bitrate"]["missing"].as_str(),
                missing,
                "{change}"
            );
        }
    }
    // Two episodes in one file hold more than one runtime. Only the list shows them for sure.
    library.sql("UPDATE tv_shows SET runtime=50").await;
    let double = (
        "Harbor.Lights.S01E02E03.1080p.WEBRip.AAC2.0.H.264-GRP",
        700 * MB,
    );
    assert_eq!(library.automatic(&[double]).await, None);
    let show: Uuid = sqlx::query_scalar("SELECT id FROM tv_shows")
        .fetch_one(&library.pool)
        .await
        .unwrap();
    let ids = serde_json::from_value(json!({"id":show,"episode":episode})).unwrap();
    let Ok(Json(list)) = crate::targeted::releases(
        Extension(Section::Tvshows),
        Extension(admin(&library.pool).await),
        State(library.pool.clone()),
        Path(ids),
        Query(serde_json::from_value(json!({})).unwrap()),
    )
    .await
    else {
        panic!("no list")
    };
    assert_eq!(list[0]["title"], double.0);
    assert_eq!(
        (&list[0]["bitrate"], &list[0]["notes"]),
        (&Value::Null, &json!([]))
    );
}
