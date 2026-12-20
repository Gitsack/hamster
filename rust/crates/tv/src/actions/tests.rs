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
    for name in ["tv_shows", "seasons", "episodes"] {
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
    pool.close().await;
    Ok(())
}
