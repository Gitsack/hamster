use super::*;
use sqlx::postgres::PgPoolOptions;

fn admin() -> Extension<User> {
    Extension(User {
        id: Uuid::nil(),
        full_name: None,
        email: "admin@example.invalid".into(),
        is_admin: true,
    })
}
fn batch(start: i32) -> Json<Add> {
    Json(Add {
        first_episode: start,
        titles: vec!["Pilot".into(), "Home".into()],
        requested: false,
    })
}

#[test]
fn rejects_empty_or_overflowing_batches() {
    assert!(validate(1, &mut batch(i32::MAX)).is_err());
    assert!(validate(0, &mut batch(1)).is_ok());
    let mut invalid = batch(1);
    invalid.titles[1] = "  ".into();
    assert!(validate(1, &mut invalid).is_err());
}

#[tokio::test]
async fn non_admin_cannot_edit() {
    let pool = PgPoolOptions::new()
        .connect_lazy("postgres://localhost/not_used")
        .unwrap();
    let mut reader = admin();
    reader.0.is_admin = false;
    assert_eq!(
        remove(
            reader.clone(),
            State(pool.clone()),
            Path((Uuid::nil(), Uuid::nil())),
            Json(Removal { confirm: true })
        )
        .await
        .unwrap_err()
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        add(reader, State(pool), Path((Uuid::nil(), 1)), batch(1))
            .await
            .unwrap_err()
            .0,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn manual_episodes_and_scoped_requests() -> Result<(), sqlx::Error> {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await?;
    sqlx::query("SET search_path TO pg_temp, pg_catalog")
        .execute(&pool)
        .await?;
    for name in [
        "tv_shows",
        "app_settings",
        "seasons",
        "episodes",
        "episode_files",
        "downloads",
        "history",
        "media_versions",
        "blacklisted_releases",
    ] {
        sqlx::query(&format!(
            "CREATE TEMP TABLE {name} (LIKE public.{name} INCLUDING DEFAULTS INCLUDING INDEXES)"
        ))
        .execute(&pool)
        .await?;
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO tv_shows(title,created_at) VALUES('Local',now()) RETURNING id",
    )
    .fetch_one(&pool)
    .await?;
    let other: Uuid = sqlx::query_scalar(
        "INSERT INTO tv_shows(title,tmdb_id,created_at) VALUES('Other','32',now()) RETURNING id",
    )
    .fetch_one(&pool)
    .await?;
    let create = |show, n, start| add(admin(), State(pool.clone()), Path((show, n)), batch(start));
    assert_eq!(
        create(other, 1, 1).await.unwrap_err().0,
        StatusCode::CONFLICT
    );
    assert_eq!(create(id, 1, 1).await.unwrap().0, StatusCode::CREATED);
    assert_eq!(create(id, 1, 2).await.unwrap_err().0, StatusCode::CONFLICT);
    assert_eq!(create(id, 1, 3).await.unwrap().0, StatusCode::CREATED);
    assert_eq!(create(id, 2, 1).await.unwrap().0, StatusCode::CREATED);
    assert_eq!(
        sqlx::query_as::<_, (i32, i32)>(
            "SELECT season_count,episode_count FROM tv_shows WHERE id=$1"
        )
        .bind(id)
        .fetch_one(&pool)
        .await?,
        (2, 6)
    );
    let ep: Uuid = sqlx::query_scalar(
        "UPDATE episodes SET has_file=true WHERE season_number=1 AND episode_number=1 RETURNING id",
    )
    .fetch_one(&pool)
    .await?;
    let single = |show, requested| {
        episode_request(
            admin(),
            State(pool.clone()),
            Path((show, ep)),
            Json(Wanted {
                requested: Some(requested),
            }),
        )
    };
    let group = |requested| {
        season_request(
            admin(),
            State(pool.clone()),
            Path((id, 1)),
            Json(Wanted {
                requested: Some(requested),
            }),
        )
    };
    let count = || {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM episodes WHERE requested")
            .fetch_one(&pool)
    };
    assert_eq!(
        single(other, true).await.unwrap_err().0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(group(true).await.unwrap().0["requested"], true);
    assert_eq!(count().await?, 4);
    assert_eq!(single(id, false).await.unwrap().0["requested"], false);
    assert_eq!(count().await?, 3);
    assert_eq!(group(false).await.unwrap().0["requested"], false);
    assert_eq!(count().await?, 0);
    assert!(
        sqlx::query_scalar::<_, bool>("SELECT has_file FROM episodes WHERE id=$1")
            .bind(ep)
            .fetch_one(&pool)
            .await?
    );
    let delete = |show, episode, confirm| {
        remove(
            admin(),
            State(pool.clone()),
            Path((show, episode)),
            Json(Removal { confirm }),
        )
    };
    assert_eq!(
        delete(id, ep, true).await.unwrap_err().0,
        StatusCode::CONFLICT
    );
    let target: Uuid =
        sqlx::query_scalar("SELECT id FROM episodes WHERE season_number=1 AND episode_number=2")
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        delete(id, target, false).await.unwrap_err().0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        delete(other, target, true).await.unwrap_err().0,
        StatusCode::CONFLICT
    );
    sqlx::query("UPDATE tv_shows SET tmdb_id=NULL WHERE id=$1")
        .bind(other)
        .execute(&pool)
        .await?;
    assert_eq!(
        delete(other, target, true).await.unwrap_err().0,
        StatusCode::NOT_FOUND
    );
    for field in [
        "episode_file_id=gen_random_uuid()",
        "tmdb_id='111'",
        "requested=true",
    ] {
        sqlx::query(&format!("UPDATE episodes SET {field} WHERE id=$1"))
            .bind(target)
            .execute(&pool)
            .await?;
        assert_eq!(
            delete(id, target, true).await.unwrap_err().0,
            StatusCode::CONFLICT
        );
        sqlx::query(
            "UPDATE episodes SET episode_file_id=NULL, tmdb_id=NULL,requested=false WHERE id=$1",
        )
        .bind(target)
        .execute(&pool)
        .await?;
    }
    for (table, values) in [
        (
            "episode_files",
            "(episode_id,tv_show_id,relative_path,size_bytes,created_at) VALUES($1,$1,'file.mkv',100,now())",
        ),
        (
            "downloads",
            "(episode_id,title,status,created_at) VALUES($1,'Show','queued',now())",
        ),
        (
            "history",
            "(episode_id,event_type,created_at) VALUES($1,'grabbed',now())",
        ),
        (
            "media_versions",
            "(episode_id,label,created_at) VALUES($1,'test',now())",
        ),
        (
            "blacklisted_releases",
            "(episode_id,guid,indexer,title,reason,failure_type,blacklisted_at,expires_at,created_at) VALUES($1,'1','test','Show','test','test',now(),now(),now())",
        ),
    ] {
        sqlx::query(&format!("INSERT INTO {table} {values}"))
            .bind(target)
            .execute(&pool)
            .await?;
        assert_eq!(
            delete(id, target, true).await.unwrap_err().0,
            StatusCode::CONFLICT,
            "{table}"
        );
        assert_eq!(
            sqlx::query(&format!("DELETE FROM {table} WHERE episode_id=$1"))
                .bind(target)
                .execute(&pool)
                .await?
                .rows_affected(),
            1
        );
    }
    assert_eq!(delete(id, target, true).await.unwrap().0["removed"], true);
    assert_eq!(
        delete(id, target, true).await.unwrap_err().0,
        StatusCode::NOT_FOUND
    );
    let counts:(i32,i32,bool)=sqlx::query_as("SELECT t.episode_count,s.episode_count,s.requested FROM tv_shows t JOIN seasons s ON s.tv_show_id=t.id WHERE t.id=$1 AND s.season_number=1").bind(id).fetch_one(&pool).await?;
    assert_eq!(counts, (5, 3, false));
    use crate::follow::*;
    sqlx::query("UPDATE tv_shows SET tmdb_id='32' WHERE id=$1")
        .bind(other)
        .execute(&pool)
        .await?;
    let future = |enabled| {
        change(
            admin(),
            State(pool.clone()),
            Path(other),
            Json(Choice { enabled }),
        )
    };
    assert_eq!(future(true).await.unwrap().0["enabled"], true);
    let (token, show, tmdb) = claim(&pool).await.unwrap().unwrap();
    assert_eq!((show, tmdb), (other, "32".into()));
    assert!(claim(&pool).await.unwrap().is_none());
    let today: String = sqlx::query_scalar("SELECT current_date::text")
        .fetch_one(&pool)
        .await?;
    // Only the date is kept. Even a known airtime would not delay the request within its day.
    let guide = json!({"name":"The Road","season_number":2,"poster_path":"/sky.jpg","episodes":[
        {"season_number":2,"episode_number":1,"name":"Past","air_date":"2019-01-01"},
        {"season_number":2,"episode_number":2,"name":"Today","air_date":format!("{today}T23:59:00Z"),"still_path":"/still.jpg"},
        {"season_number":2,"episode_number":3,"name":"Tomorrow","air_date":"2999-01-01"}
    ]});
    let mut tx = pool.begin().await?;
    sync(&mut tx, other, 2, &guide).await.unwrap();
    advance(&mut tx, token, other).await.unwrap();
    sync(&mut tx, other, 2, &guide).await.unwrap();
    let flags: Vec<bool> = sqlx::query_scalar(
        "SELECT requested FROM episodes WHERE tv_show_id=$1 ORDER BY episode_number",
    )
    .bind(other)
    .fetch_all(&mut *tx)
    .await?;
    assert_eq!(flags, [false, true, false]);
    let kept: String = sqlx::query_scalar(
        "SELECT air_date::text FROM episodes WHERE tv_show_id=$1 AND episode_number=2",
    )
    .bind(other)
    .fetch_one(&mut *tx)
    .await?;
    assert_eq!(kept, today);
    sqlx::query("UPDATE episodes SET requested=false WHERE tv_show_id=$1")
        .bind(other)
        .execute(&mut *tx)
        .await?;
    advance(&mut tx, token, other).await.unwrap();
    tx.commit().await?;
    assert_eq!(
        request_missing(admin(), State(pool.clone()), Path(other))
            .await
            .unwrap()
            .0["count"],
        2
    );
    assert_eq!(future(false).await.unwrap().0["enabled"], false);
    assert_eq!(
        status(admin(), State(pool.clone()), Path(other))
            .await
            .unwrap()
            .0["enabled"],
        false
    );
    pool.close().await;
    Ok(())
}
