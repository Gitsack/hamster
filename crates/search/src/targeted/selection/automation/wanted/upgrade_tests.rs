//! Automatic upgrades of files that Hamster saved a quality for. Indexer and client are mocks.
use super::*;

/// Independent of the tags that scoring knows: whatever turns one of the possible sources into
/// another, the others must not decide alone.
#[test]
fn an_unexpected_source_leaves_the_file_unknown() {
    let order = [2, 5, 7];
    let read = |poor: &str| {
        readings("The.Harbor.Cam.2026.1080p.mkv", |name| {
            let source = ["BluRay", "WEB", "HDTV"]
                .into_iter()
                .find(|source| name.starts_with(source));
            let quality = match source {
                Some(source) if source == poor => json!({"source":"CAM","resolution":"1080p"}),
                Some("BluRay") => {
                    json!({"source":"BluRay","resolution":"1080p","name":"Bluray 1080p"})
                }
                Some("WEB") => json!({"source":"WEB","resolution":"1080p","name":"Web 1080p"}),
                Some(_) => json!({"source":"HDTV","resolution":"1080p","name":"HDTV 1080p"}),
                None => json!({"resolution":"1080p","name":"Web 1080p"}),
            };
            json!({"quality":quality})
        })
    };
    assert_eq!(read("").len(), 3);
    for poor in ["BluRay", "WEB", "HDTV"] {
        assert!(below_cutoff(&order, &read(poor), 2).is_none(), "{poor}");
        assert!(read(poor).is_empty(), "{poor}");
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn a_guessed_source_never_replaces_a_file() -> Result<(), sqlx::Error> {
    let (pool, _serial) = temporary_library().await?;
    // The offers are Web and Bluray 1080p for whatever is searched.
    let mock = Router::new()
        .route("/api", get(|Query(query): Query<std::collections::HashMap<String, String>>| async move {
            let name = query["q"].replace(' ', ".");
            let rows: String = ["WEB-DL", "BluRay"].map(|source| format!(
                r#"<item><title>{name}.1080p.{source}.x264-GRP</title><enclosure length="123" url="/file"/></item>"#)).concat();
            format!("<rss><channel>{rows}</channel></rss>")
        }).post(|| async { Json(json!({"status":true,"nzo_ids":[Uuid::new_v4()]})) }))
        .route("/file", get(|| async { "<nzb/>" }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
    for (sql, settings) in [
        (
            "INSERT INTO indexers(name,type,settings,created_at) VALUES('Mock','newznab',$1,now())",
            json!({"baseUrl":format!("http://{addr}"),"apiKey":"mockonly"}),
        ),
        (
            "INSERT INTO download_clients(name,type,settings,created_at) VALUES('Mock','sabnzbd',$1,now())",
            json!({"host":"127.0.0.1","port":addr.port(),"apiKey":"mockonly"}),
        ),
    ] {
        sqlx::query(sql).bind(settings).execute(&pool).await?;
    }
    let user = User {
        id: Uuid::new_v4(),
        email: String::new(),
        full_name: None,
        is_admin: true,
    };
    sqlx::query("INSERT INTO users(id,email,password,is_admin,created_at) VALUES($1,'admin@test','none',true,now())")
        .bind(user.id).execute(&pool).await?;
    sqlx::raw_sql("INSERT INTO quality_profiles(name,media_type,cutoff,items,upgrade_allowed,created_at)
            SELECT m,m,2,jsonb_agg(jsonb_build_object('id',id,'allowed',true)),true,now()
            FROM unnest(ARRAY['movies','tv']) m,unnest(ARRAY[1,2,4,5,7,3,6,8,9]) id GROUP BY m;
        INSERT INTO movies(title,year,quality_profile_id,has_file,monitored,created_at)
            SELECT 'North Harbor',2024,id,true,true,now() FROM quality_profiles WHERE name='movies';
        INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) SELECT id,'film.mkv',1,now() FROM movies;
        INSERT INTO tv_shows(title,quality_profile_id,monitored,created_at) SELECT 'Skyline',id,true,now() FROM quality_profiles WHERE name='tv';
        CREATE TEMP TABLE seasons (LIKE public.seasons INCLUDING ALL);
        INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,air_date,has_file,created_at)
            SELECT id,id,1,2,'Fog','2024-01-02',true,now() FROM tv_shows;
        INSERT INTO episode_files(episode_id,tv_show_id,relative_path,size_bytes,created_at) SELECT id,tv_show_id,'x.mkv',1,now() FROM episodes;")
        .execute(&pool).await?;
    for (section, files) in [("movies", "movie_files"), ("tvshows", "episode_files")] {
        let configured = async |upgrades: bool| {
            let revision = settings(&mut pool.acquire().await.unwrap())
                .await
                .unwrap()
                .revision;
            let rules = LIBRARIES
                .iter()
                .map(|(key, _)| {
                    let on = *key == section;
                    let rule = Rule {
                        mode: if on { Mode::Automatic } else { Mode::Manual },
                        upgrades: on && upgrades,
                    };
                    (key.to_string(), rule)
                })
                .collect();
            let change = Change {
                revision,
                rules,
                confirm_automatic: true,
            };
            let saved = configure(State(pool.clone()), Extension(user.clone()), Json(change)).await;
            assert!(saved.is_ok());
        };
        // One pass of the scheduler for a file that was renamed on import, or for an older file
        // that only has its name.
        let upgrade = async |file: &str, cutoff: usize, allowed: bool| {
            let (path, quality) = if file.ends_with(".mkv") {
                (file, "NULL".to_owned())
            } else {
                ("North Harbor (2024).mkv", format!("'{file}'"))
            };
            sqlx::raw_sql(&format!("UPDATE {files} SET relative_path='{path}',quality={quality};
                UPDATE quality_profiles SET cutoff={cutoff},upgrade_allowed={allowed};
                DELETE FROM downloads; DELETE FROM history; DELETE FROM app_settings WHERE key LIKE 'searchAttempt:%'"))
                .execute(&pool).await.unwrap();
            assert!(inspect(&pool, Trigger::Schedule, None).await.is_ok());
            let sent: Vec<String> = sqlx::query_scalar("SELECT title FROM downloads")
                .fetch_all(&pool)
                .await
                .unwrap();
            assert!(
                sent.len() < 2 && sent.iter().all(|title| title.contains("BluRay")),
                "{sent:?}"
            );
            !sent.is_empty()
        };
        const BLURAY_1080P: usize = 2;
        const WEB_1080P: usize = 5;
        const HDTV_1080P: usize = 7;
        const BLURAY_720P: usize = 3;
        const WEB_720P: usize = 6;
        const HDTV_720P: usize = 8;
        configured(true).await;
        for (file, cutoff, upgraded) in [
            // Saved without a source. Scoring alone reads HDTV 720p, Web 1080p and Web 2160p.
            ("720p", WEB_720P, false),
            ("720p", WEB_1080P, false),
            ("720p", BLURAY_1080P, false),
            ("1080p", BLURAY_1080P, false),
            ("1080p", WEB_1080P, false),
            ("2160p", BLURAY_1080P, false),
            ("480p", WEB_1080P, false),
            // Saved with a source: below, at and above the cutoff.
            ("HDTV 720p", WEB_720P, true),
            ("HDTV 720p", HDTV_720P, false),
            ("Web 720p", HDTV_720P, false),
            ("HDTV 1080p", WEB_1080P, true),
            ("Web 1080p", BLURAY_1080P, true),
            ("Web 1080p", WEB_1080P, false),
            ("Web 1080p", HDTV_1080P, false),
            ("Bluray 1080p", BLURAY_1080P, false),
            // No saved quality, so the file name counts as before, but without the guess.
            ("North.Harbor.2024.720p.WEB-DL.mkv", BLURAY_1080P, true),
            ("North.Harbor.2024.1080p.x264.mkv", BLURAY_1080P, false),
            ("North.Harbor.2024.720p.x264.mkv", WEB_720P, false),
            ("North.Harbor.2024.720p.x264.mkv", BLURAY_1080P, true),
            ("North Harbor (2024).mkv", BLURAY_1080P, false),
            // A title that can be read as a poor source leaves the file unknown.
            (
                "The.Harbor.Cam.2026.1080p.x264-GRP.mkv",
                BLURAY_1080P,
                false,
            ),
            ("The.Harbor.Cam.2026.1080p.x264-GRP.mkv", WEB_1080P, false),
            ("The.Screener.2026.720p.x264-GRP.mkv", BLURAY_720P, false),
            ("The.Screener.2026.720p.x264-GRP.mkv", WEB_720P, false),
            ("The.Screener.2026.720p.x264-GRP.mkv", BLURAY_1080P, false),
            (
                "The.Harbor.Cam.2026.1080p.WEB-DL.x264-GRP.mkv",
                WEB_1080P,
                false,
            ),
        ] {
            let sent = upgrade(file, cutoff, true).await;
            assert_eq!(sent, upgraded, "{section}: {file}, cutoff {cutoff}");
        }
        // Allow upgrades of the profile, then Check upgrades of the library.
        assert!(
            !upgrade("Web 1080p", BLURAY_1080P, false).await,
            "{section}"
        );
        configured(false).await;
        assert!(!upgrade("Web 1080p", BLURAY_1080P, true).await, "{section}");
    }
    task.abort();
    Ok(())
}
