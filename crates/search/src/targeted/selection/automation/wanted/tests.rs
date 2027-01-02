use super::*;

async fn wanted_items(pool: &PgPool, table: &str) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar(&format!("SELECT id FROM {table} ORDER BY created_at,id"))
        .fetch_all(pool)
        .await
}

// One test, because a run and the request queue are shared by the process.
#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn missing_page_searches_are_capped_recorded_and_never_send_in_manual_mode()
-> Result<(), sqlx::Error> {
    let (pool, _serial) = temporary_library().await?;
    let mock = Router::new()
        .route("/api", get(|Query(query): Query<HashMap<String, String>>| async move {
            let name = query["q"].replace(' ', ".");
            if name.starts_with("Quiet") {
                "<rss><channel/></rss>".to_owned()
            } else if name.starts_with("Broken") {
                "unavailable".to_owned()
            } else {
                format!(r#"<rss><channel><item><title>{name}.1080p.WEB</title><enclosure length="123" url="/file"/></item></channel></rss>"#)
            }
        }).post(|| async { Json(json!({"status":true,"nzo_ids":[Uuid::new_v4()]})) }))
        .route("/file", get(|| async { "<nzb/>" }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
    sqlx::query(
        "INSERT INTO indexers(name,type,settings,created_at) VALUES('Source','newznab',$1,now())",
    )
    .bind(json!({"baseUrl":format!("http://{addr}"),"apiKey":"private"}))
    .execute(&pool)
    .await?;
    sqlx::query("INSERT INTO download_clients(name,type,settings,created_at) VALUES('Client','sabnzbd',$1,now())")
        .bind(json!({"host":"127.0.0.1","port":addr.port(),"apiKey":"private"}))
        .execute(&pool)
        .await?;
    let user = User {
        id: Uuid::new_v4(),
        email: String::new(),
        full_name: None,
        is_admin: true,
    };
    sqlx::query("INSERT INTO users(id,email,password,is_admin,created_at) VALUES($1,'admin@test','none',true,now())")
        .bind(user.id)
        .execute(&pool)
        .await?;
    sqlx::raw_sql("INSERT INTO quality_profiles(name,media_type,cutoff,items,created_at) VALUES('HD','movies',5,'[{\"id\":5,\"allowed\":true},{\"id\":6,\"allowed\":true}]',now());
        INSERT INTO movies(title,year,quality_profile_id,requested,created_at)
            SELECT 'River '||chr(64+n),2024,id,true,now()+n*interval '1 second' FROM quality_profiles,generate_series(1,26) n;
        INSERT INTO movies(title,year,requested,created_at) VALUES('Unassigned',2024,true,now()+interval '1 hour');")
        .execute(&pool)
        .await?;
    let ids = wanted_items(&pool, "movies").await?;
    let single = |id: Uuid| {
        search(
            State(pool.clone()),
            Extension(user.clone()),
            Json(Item { item_id: id }),
        )
    };
    let downloads =
        || sqlx::query_scalar::<_, i64>("SELECT count(*) FROM downloads").fetch_one(&pool);

    // The page offers 27 titles. A run takes 25 with a profile, oldest first.
    let mut conn = pool.acquire().await?;
    let run = select(&mut conn, &ids).await.unwrap();
    assert_eq!(run, ids[..25]);
    drop(conn);
    // Titles that were checked move to the back of the next run.
    sqlx::query("INSERT INTO app_settings(key,value,created_at,updated_at) SELECT 'searchAttempt:'||i,'{\"phase\":\"skipped\"}',now(),now() FROM unnest($1::uuid[]) i")
        .bind(&ids[..25])
        .execute(&pool)
        .await?;
    let mut conn = pool.acquire().await?;
    assert_eq!(select(&mut conn, &ids).await.unwrap()[0], ids[25]);
    drop(conn);

    // Without automation rules a single search finds a match, records it and waits.
    let match_ = single(ids[0]).await.unwrap().0;
    assert_eq!(match_["found"], true, "{match_}");
    assert_eq!(downloads().await?, 0);
    let token = serde_json::from_value(match_["confirmToken"].clone()).unwrap();
    let sent = dispatch_checked(&pool, user.clone(), token).await.unwrap();
    assert_eq!(sent.0["grabbed"], true);
    assert_eq!(downloads().await?, 1);
    let phase = |id: Uuid| {
        sqlx::query_scalar::<_, Value>("SELECT value FROM app_settings WHERE key=$1")
            .bind(key(id))
            .fetch_one(&pool)
    };
    assert_eq!(phase(ids[0]).await?["phase"], "queued");
    // Titles that cannot be searched say why.
    let queued = single(ids[0]).await.unwrap().0;
    assert_eq!(queued["message"], "Already in the queue.");
    let unassigned = single(ids[26]).await.unwrap().0;
    assert_eq!(unassigned["message"], "Assign a quality profile first.");

    // A run records its matches and sends nothing while the library is manual.
    sqlx::query("UPDATE movies SET title='Quiet' WHERE id=$1")
        .bind(ids[1])
        .execute(&pool)
        .await?;
    *RUN.lock().unwrap() = Some(Run {
        running: true,
        total: 2,
        done: 0,
        found: 0,
        sent: 0,
        current: None,
        message: None,
    });
    let visible = |ids: &[Uuid]| {
        search_all(
            State(pool.clone()),
            Extension(user.clone()),
            Json(Visible {
                item_ids: ids.to_vec(),
            }),
        )
    };
    assert_eq!(
        visible(&ids[1..3]).await.unwrap_err().0,
        StatusCode::CONFLICT
    );
    run_all(
        pool.clone(),
        user.clone(),
        ids[1..3].to_vec(),
        Duration::ZERO,
    )
    .await;
    let state = progress().await.unwrap().0;
    assert_eq!(state["done"], 2, "{state}");
    assert_eq!(state["found"], 1);
    assert_eq!(state["running"], false);
    assert_eq!(downloads().await?, 1);
    let quiet = phase(ids[1]).await?;
    assert_eq!(quiet["phase"], "skipped");
    assert_eq!(quiet["skipped"], json!({}));
    assert_eq!(phase(ids[2]).await?["phase"], "suggested");

    // A run stops when no indexer answers instead of repeating the failure.
    sqlx::query("UPDATE movies SET title='Broken' WHERE id=ANY($1)")
        .bind(&ids[3..6])
        .execute(&pool)
        .await?;
    run_all(
        pool.clone(),
        user.clone(),
        ids[3..6].to_vec(),
        Duration::ZERO,
    )
    .await;
    let state = progress().await.unwrap().0;
    assert_eq!(state["done"], 3, "{state}");
    assert_eq!(state["message"], UNANSWERED);

    // Automatic libraries send what a run finds, as scheduled checks do.
    let rules = LIBRARIES.iter().map(|(section, _)| {
        let mode = if *section == "movies" {
            Mode::Automatic
        } else {
            Mode::Manual
        };
        (
            section.to_string(),
            Rule {
                mode,
                upgrades: false,
            },
        )
    });
    let _ = configure(
        State(pool.clone()),
        Extension(user.clone()),
        Json(Change {
            revision: Uuid::nil(),
            rules: rules.collect(),
            confirm_automatic: true,
        }),
    )
    .await
    .unwrap();
    run_all(pool.clone(), user.clone(), vec![ids[6]], Duration::ZERO).await;
    let automatic = phase(ids[6]).await?;
    assert_eq!(downloads().await?, 2, "{automatic}");
    assert_eq!(automatic["phase"], "queued");
    task.abort();
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn cutoff_lists_no_file_because_of_a_guessed_source() -> Result<(), sqlx::Error> {
    let (pool, _serial) = temporary_library().await?;
    sqlx::raw_sql("INSERT INTO quality_profiles(name,cutoff,items,upgrade_allowed,created_at)
            SELECT 'HD',2,jsonb_agg(jsonb_build_object('id',id,'allowed',id IN (1,2,5,7))),true,now() FROM unnest(ARRAY[1,2,4,5,7,3,6,8,9]) id;
        INSERT INTO movies(title,year,quality_profile_id,monitored,has_file,created_at)
            SELECT t,2024,id,true,true,now() FROM quality_profiles,unnest(ARRAY['1080p','720p','2160p','Web 1080p','CAM 1080p']) t;
        INSERT INTO movie_files(movie_id,relative_path,quality,size_bytes,created_at) SELECT id,'North Harbor (2024).mkv',title,1,now() FROM movies;
        INSERT INTO movies(title,year,quality_profile_id,monitored,has_file,created_at)
            SELECT t,2024,id,true,true,now() FROM quality_profiles,unnest(ARRAY['Old.720p.x264.mkv','Old.1080p.x264.mkv']) t;
        INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) SELECT id,title,1,now() FROM movies WHERE title LIKE 'Old%';
        INSERT INTO tv_shows(title,quality_profile_id,monitored,created_at) SELECT 'Skyline',id,true,now() FROM quality_profiles;
        INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,has_file,created_at)
            SELECT id,id,1,n,'Part',true,now() FROM tv_shows,generate_series(1,2) n;
        INSERT INTO episode_files(episode_id,tv_show_id,relative_path,quality,size_bytes,created_at)
            SELECT id,tv_show_id,'x.mkv',CASE episode_number WHEN 1 THEN '720p' ELSE 'HDTV 720p' END,1,now() FROM episodes;")
        .execute(&pool)
        .await?;
    let list = async |sections: &str| {
        let filter = Filter {
            sections: sections.into(),
            q: String::new(),
            sort: "Name (A–Z)".into(),
            offset: 0,
        };
        let found = cutoff(State(pool.clone()), Query(filter)).await.unwrap().0;
        let rows = found["items"].as_array().unwrap();
        rows.iter()
            .map(|row| row["quality"].clone())
            .collect::<Vec<_>>()
    };
    // A saved quality without a source stays out. A file that only has its name to go by is
    // listed when it is below the cutoff from any source, so 720p but not 1080p.
    assert_eq!(list("movies").await, ["720p, source unknown", "Web 1080p"]);
    assert_eq!(list("tvshows").await, ["HDTV 720p"]);
    Ok(())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn cutoff_lists_only_files_a_search_could_improve() -> Result<(), sqlx::Error> {
    let (pool, _serial) = temporary_library().await?;
    sqlx::raw_sql("INSERT INTO quality_profiles(name,cutoff,items,upgrade_allowed,created_at) VALUES
            ('HD',5,'[{\"id\":4,\"allowed\":true},{\"id\":5,\"allowed\":true},{\"id\":6,\"allowed\":true},{\"id\":9,\"allowed\":true}]',true,now()),
            ('Fixed',5,'[{\"id\":5,\"allowed\":true},{\"id\":6,\"allowed\":true}]',false,now());
        INSERT INTO movies(title,year,quality_profile_id,monitored,has_file,created_at)
            SELECT t,2024,id,t<>'Unfollowed',true,now() FROM quality_profiles,
            unnest(ARRAY['Above','At','The Below','From name','Unknown','Unfollowed']) t WHERE name='HD';
        INSERT INTO movies(title,year,quality_profile_id,monitored,has_file,created_at)
            SELECT 'No upgrades',2024,id,true,true,now() FROM quality_profiles WHERE name='Fixed';
        INSERT INTO movie_files(movie_id,relative_path,quality,size_bytes,created_at)
            SELECT id,title||'/film.720p.WEB.mkv',CASE title WHEN 'Above' THEN 'Web 2160p' WHEN 'At' THEN 'Web 1080p'
                WHEN 'From name' THEN '' WHEN 'Unknown' THEN 'Original' ELSE 'Web 720p' END,1,now() FROM movies;
        INSERT INTO tv_shows(title,quality_profile_id,monitored,created_at) SELECT 'Skyline',id,true,now() FROM quality_profiles WHERE name='HD';
        INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,has_file,created_at)
            SELECT id,id,s,n,'Part',true,now() FROM tv_shows,generate_series(1,2) s,generate_series(1,30) n;
        INSERT INTO episode_files(episode_id,tv_show_id,relative_path,quality,size_bytes,created_at)
            SELECT id,tv_show_id,'x.mkv',CASE WHEN episode_number=1 THEN 'Web 1080p' ELSE 'DVD' END,1,now() FROM episodes;")
        .execute(&pool)
        .await?;
    let page = |sections: &str, q: &str, offset| {
        cutoff(
            State(pool.clone()),
            Query(Filter {
                sections: sections.into(),
                q: q.into(),
                sort: "Name (A–Z)".into(),
                offset,
            }),
        )
    };
    let movies = page("movies", "", 0).await.unwrap().0;
    let titles: Vec<_> = movies["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["title"].clone())
        .collect();
    assert_eq!(titles, ["The Below", "From name"]);
    assert_eq!(movies["items"][1]["quality"], "Web 720p");
    assert_eq!(movies["items"][0]["cutoff"], "Web 1080p");
    let both = page("movies,tvshows", "", 0).await.unwrap().0;
    assert_eq!(both["total"], 60);
    assert_eq!(both["items"].as_array().unwrap().len(), PAGE);
    assert_eq!(both["items"][2]["subtitle"], "S1 E2 · Part");
    assert_eq!(both["items"][2]["groupTotal"], 58);
    assert_eq!(both["items"][2]["seasonTotal"], 29);
    let rest = page("movies,tvshows", "", 50).await.unwrap().0;
    assert_eq!(rest["items"].as_array().unwrap().len(), 10);
    let filtered = page("movies,tvshows", "s2 e10", 0).await.unwrap().0;
    assert_eq!(filtered["total"], 1);
    Ok(())
}
