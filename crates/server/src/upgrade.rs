use sqlx::PgPool;

// Existing installations may have different batch numbers and IDs.
const VERSION: i32 = 66;
const STEPS: [(&str, &str); 5] = [
    (
        "1781000000008_create_movie_versions",
        include_str!("versions.sql"),
    ),
    (
        "1781000000009_versions_for_episodes",
        include_str!("episodes.sql"),
    ),
    (
        "1781000000010_add_keep_only_to_media_versions",
        "ALTER TABLE media_versions ADD COLUMN keep_only boolean NOT NULL DEFAULT false",
    ),
    // Never delete historical downloads automatically. Duplicate active rows abort the transaction.
    (
        "1781000000011_unique_active_download_external_id",
        "CREATE UNIQUE INDEX downloads_client_external_id_active_unique ON downloads (download_client_id, external_id) WHERE external_id IS NOT NULL AND status IN ('queued','downloading','paused','importing')",
    ),
    (
        "1781000000012_media_formats",
        include_str!("media-formats.sql"),
    ),
];

pub async fn check(pool: &PgPool, migrate: bool) -> Result<(), Box<dyn std::error::Error>> {
    let mut tx = pool.begin().await?;
    sqlx::raw_sql("SET LOCAL search_path = public, pg_catalog; SET LOCAL lock_timeout = '10s'")
        .execute(&mut *tx)
        .await?;
    if migrate {
        sqlx::query("SELECT pg_advisory_xact_lock(379432129)")
            .execute(&mut *tx)
            .await?;
    }
    let (native, previous) = sqlx::query_as::<_, (bool, bool)>(
        "SELECT to_regclass('public.hamster_schema') IS NOT NULL,
                to_regclass('public.adonis_schema') IS NOT NULL",
    )
    .fetch_one(&mut *tx)
    .await?;
    match (native, previous) {
        (true, false) => {
            let versions =
                sqlx::query_scalar::<_, i32>("SELECT version FROM public.hamster_schema")
                    .fetch_all(&mut *tx)
                    .await?;
            if versions != [VERSION] {
                return Err("Unsupported Hamster schema version".into());
            }
        }
        (false, true) => check_previous(&mut tx, migrate).await?,
        (false, false) => return Err(
            "Missing Hamster schema. Check the database or use --init EMAIL on an empty database."
                .into(),
        ),
        (true, true) => return Err("Ambiguous Hamster migration history".into()),
    }
    sqlx::query("SELECT u.email,m.version_label,e.version_label,v.keep_only,p.for_tv,b.issue,a.external_id,f.kind FROM users u,movie_files m,episode_files e,media_versions v,version_profiles p,books b,authors a,movies f LIMIT 0").execute(&mut *tx).await?;
    if !sqlx::query_scalar::<_,bool>("SELECT EXISTS (SELECT FROM pg_index WHERE indexrelid=to_regclass('public.downloads_client_external_id_active_unique') AND indrelid='public.downloads'::regclass AND indisvalid AND indisunique)").fetch_one(&mut *tx).await? {
        return Err("Missing active-download index. Check database integrity.".into());
    }
    // This additive table is independent of the frozen 1.x migration ledger.
    if migrate && !has_sessions(&mut tx).await? {
        sqlx::raw_sql(include_str!("sessions.sql"))
            .execute(&mut *tx)
            .await?;
    }
    if migrate && !crate::watched::has_table(&mut tx).await? {
        sqlx::raw_sql(include_str!("watched.sql"))
            .execute(&mut *tx)
            .await?;
    }
    if migrate && !crate::reports::has_table(&mut tx).await? {
        sqlx::raw_sql(include_str!("reports.sql"))
            .execute(&mut *tx)
            .await?;
    }
    if migrate
        && sqlx::query_scalar::<_, bool>("SELECT to_regclass('public.folder_checks') IS NULL")
            .fetch_one(&mut *tx)
            .await?
    {
        sqlx::raw_sql(include_str!("folder-checks.sql"))
            .execute(&mut *tx)
            .await?;
    }
    // Additive lookup indexes. Only take the table locks when one is missing.
    if migrate
        && sqlx::query_scalar::<_, bool>(
            "SELECT to_regclass('public.book_files_book_id_index') IS NULL
                OR to_regclass('public.episode_files_episode_id_index') IS NULL
                OR to_regclass('public.track_files_track_id_index') IS NULL",
        )
        .fetch_one(&mut *tx)
        .await?
    {
        sqlx::raw_sql(include_str!("failure-indexes.sql"))
            .execute(&mut *tx)
            .await?;
    }
    // Only take the table locks when a path column still has its old limit.
    if migrate
        && sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT FROM pg_attribute
                WHERE attrelid IN ('public.movie_files'::regclass, 'public.episode_files'::regclass,
                    'public.book_files'::regclass, 'public.media_versions'::regclass)
                AND attname='relative_path' AND atttypid<>'text'::regtype)",
        )
        .fetch_one(&mut *tx)
        .await?
    {
        sqlx::raw_sql(include_str!("file-paths.sql"))
            .execute(&mut *tx)
            .await?;
    }
    if migrate {
        genre_names(&mut tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

// TMDB's official English genre names (movie and TV lists; shared IDs agree).
const TMDB_GENRES: &str = "(VALUES (12,'Adventure'),(14,'Fantasy'),(16,'Animation'),(18,'Drama'),(27,'Horror'),(28,'Action'),(35,'Comedy'),(36,'History'),(37,'Western'),(53,'Thriller'),(80,'Crime'),(99,'Documentary'),(878,'Science Fiction'),(9648,'Mystery'),(10402,'Music'),(10749,'Romance'),(10751,'Family'),(10752,'War'),(10759,'Action & Adventure'),(10762,'Kids'),(10763,'News'),(10764,'Reality'),(10765,'Sci-Fi & Fantasy'),(10766,'Soap'),(10767,'Talk'),(10768,'War & Politics'),(10770,'TV Movie'))";

// Early imports stored TMDB genre IDs instead of names. Idempotent: rows without
// numeric entries are untouched. Unknown IDs are dropped, duplicates removed.
async fn genre_names(conn: &mut sqlx::PgConnection) -> Result<(), sqlx::Error> {
    for table in ["movies", "tv_shows"] {
        let sql = format!(
            "UPDATE {table} t SET genres = (
               SELECT coalesce(json_agg(n ORDER BY o), '[]'::json) FROM (
                 SELECT n, min(o) o FROM (
                   SELECT CASE WHEN e.v ~ '^[0-9]+$' THEN (SELECT g.n FROM {TMDB_GENRES} g(i, n) WHERE g.i = e.v::numeric) ELSE e.v END n, e.o
                   FROM json_array_elements_text(t.genres) WITH ORDINALITY e(v, o)
                 ) x WHERE n IS NOT NULL GROUP BY n
               ) y)
             WHERE json_typeof(t.genres) = 'array'
               AND EXISTS (SELECT 1 FROM json_array_elements_text(t.genres) e(v) WHERE e.v ~ '^[0-9]+$')"
        );
        sqlx::query(&sql).execute(&mut *conn).await?;
    }
    Ok(())
}

pub async fn has_sessions(conn: &mut sqlx::PgConnection) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT to_regclass('public.hamster_sessions') IS NOT NULL")
        .fetch_one(conn)
        .await
}

// Preserve the ledger on upgraded installations so the previous image can
// still validate it. No framework, migration files or external runner needed.
async fn check_previous(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    migrate: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let expected: Vec<_> = include_str!("previous-migrations.txt").lines().collect();
    let applied = sqlx::query_scalar::<_, String>("SELECT name FROM public.adonis_schema")
        .fetch_all(&mut **tx)
        .await?;
    let base = expected
        .len()
        .checked_sub(STEPS.len())
        .ok_or("Invalid schema snapshot")?;
    if base != 61
        || expected.len() != VERSION as usize
        || applied.len() < base
        || applied.len() > expected.len()
        || !expected[..applied.len()]
            .iter()
            .all(|name| applied.iter().any(|a| a == name))
    {
        return Err("Unsupported, incomplete or newer migration history. Check the database and use Hamster 1.46.0 for older upgrades.".into());
    }
    if applied.len() < expected.len() {
        if !migrate {
            return Err("Pending migrations. Upgrade with Hamster 1.46.0 or enable HAMSTER_MIGRATE and HAMSTER_WRITABLE after backup.".into());
        }
        let batch: i32 = sqlx::query_scalar("SELECT max(batch)+1 FROM public.adonis_schema")
            .fetch_one(&mut **tx)
            .await?;
        for (i, (suffix, sql)) in STEPS.iter().enumerate().skip(applied.len() - base) {
            let name = expected[base + i];
            if name.strip_prefix("database/migrations/") != Some(*suffix) {
                return Err("Migration snapshot mismatch".into());
            }
            eprintln!("Applying {name}");
            sqlx::raw_sql(sql).execute(&mut **tx).await?;
            sqlx::query(
                "INSERT INTO public.adonis_schema(name,batch,migration_time) VALUES ($1,$2,now())",
            )
            .bind(name)
            .bind(batch)
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
    async fn numeric_genres_become_names() -> Result<(), sqlx::Error> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
            .await?;
        let mut conn = pool.acquire().await?;
        sqlx::raw_sql("CREATE TEMP TABLE movies (LIKE public.movies INCLUDING DEFAULTS);
        CREATE TEMP TABLE tv_shows (LIKE public.tv_shows INCLUDING DEFAULTS);
        INSERT INTO tv_shows(title,genres,created_at) VALUES
          ('ids','[\"18\",\"80\",\"10765\",\"10759\",\"18\",\"999999\"]',now()),
          ('names','[\"Sci-Fi & Fantasy\",\"Drama\"]',now()),
          ('none',NULL,now());
        INSERT INTO movies(title,genres,created_at) VALUES ('film','[28,\"878\",\"Drama\"]',now());")
            .execute(&mut *conn)
            .await?;
        for _ in 0..2 {
            super::genre_names(&mut conn).await?;
            let rows = sqlx::query_as::<_, (String, Option<String>)>(
                "SELECT title, genres::text FROM (SELECT title,genres FROM tv_shows UNION ALL SELECT title,genres FROM movies) a ORDER BY title",
            )
            .fetch_all(&mut *conn)
            .await?;
            let got: Vec<_> = rows
                .into_iter()
                .map(|(t, g)| (t, g.map(|g| g.replace([' ', '\n'], ""))))
                .collect();
            assert_eq!(
                got[0].1.as_deref(),
                Some("[\"Action\",\"ScienceFiction\",\"Drama\"]")
            );
            assert_eq!(
                got[1].1.as_deref(),
                Some("[\"Drama\",\"Crime\",\"Sci-Fi&Fantasy\",\"Action&Adventure\"]")
            );
            assert_eq!(got[2].1.as_deref(), Some("[\"Sci-Fi&Fantasy\",\"Drama\"]"));
            assert_eq!(got[3].1, None);
        }
        Ok(())
    }
}
