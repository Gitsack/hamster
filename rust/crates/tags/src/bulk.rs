use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Browse {
    media_type: Kind,
    tag_id: Option<Uuid>,
    search: Option<String>,
    offset: Option<u32>,
}

pub(super) async fn catalog(State(pool): State<PgPool>, Query(q): Query<Browse>) -> Reply {
    let kind = q.media_type;
    let creator = matches!(kind, Artist | Author);
    let child = matches!(kind, Album | Book);
    let name = if creator { "m.name" } else { "m.title" };
    let context = match kind {
        Movie | Tvshow => "m.year::text",
        Album => "(SELECT name FROM artists WHERE id=m.artist_id)",
        Book => "(SELECT name FROM authors WHERE id=m.author_id)",
        _ => "NULL::text",
    };
    let requested = if creator { "NULL" } else { "m.requested" };
    let monitored = if child { "NULL" } else { "m.monitored" };
    let profile = if child {
        "NULL"
    } else {
        "(SELECT name FROM quality_profiles WHERE id=m.quality_profile_id)"
    };
    let sql=format!("SELECT jsonb_build_object('id',m.id,'name',{name},'context',{context},'requested',{requested},'monitored',{monitored},'qualityProfile',{profile},
        'tags',coalesce((SELECT jsonb_agg(t.name ORDER BY t.name) FROM media_tags mt JOIN tags t ON t.id=mt.tag_id WHERE mt.media_type=$1 AND mt.media_id=m.id),'[]'))
        FROM {} m WHERE ($2::uuid IS NULL OR EXISTS (SELECT 1 FROM media_tags mt WHERE mt.media_type=$1 AND mt.media_id=m.id AND mt.tag_id=$2))
        AND strpos(lower({name}),lower($3))>0 ORDER BY lower({name}),m.id LIMIT 51 OFFSET $4",kind.table());
    let mut rows = sqlx::query_scalar::<_, Value>(&sql)
        .bind(kind.key())
        .bind(q.tag_id)
        .bind(q.search.unwrap_or_default().trim())
        .bind(i64::from(q.offset.unwrap_or_default()))
        .fetch_all(&pool)
        .await
        .map_err(db)?;
    let more = rows.len() > 50;
    rows.truncate(50);
    Ok(Json(json!({"items":rows,"more":more})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Action {
    Monitor,
    Unmonitor,
    Request,
    Unrequest,
    UpdateQualityProfile,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Edit {
    ids: Vec<Uuid>,
    action: Action,
    quality_profile_id: Option<Uuid>,
}

pub(super) async fn edit(
    State(pool): State<PgPool>,
    Extension(kind): Extension<Kind>,
    Json(mut data): Json<Edit>,
) -> Reply {
    use Action::*;
    let mut tx = pool.begin().await.map_err(db)?;
    let (column, binding) = match data.action {
        Monitor | Unmonitor if !matches!(kind, Book | Album) => {
            ("monitored", Some(matches!(data.action, Monitor)))
        }
        Request | Unrequest if !matches!(kind, Artist | Author) => {
            ("requested", Some(matches!(data.action, Request)))
        }
        UpdateQualityProfile if !matches!(kind, Book | Album) => {
            let id = data
                .quality_profile_id
                .ok_or_else(|| invalid("Select a quality profile"))?;
            sqlx::query("SELECT id FROM quality_profiles WHERE id=$1 AND (media_type=$2 OR media_type IS NULL) FOR SHARE")
                .bind(id).bind(kind.media()).fetch_optional(&mut *tx).await.map_err(db)?.ok_or_else(||invalid("Choose a profile for this library"))?;
            ("quality_profile_id", None)
        }
        _ => return Err(invalid("This action is unavailable for these items")),
    };
    lock_items(&mut tx, kind, &mut data.ids).await?;
    let extra = if column == "monitored" && matches!(kind, Artist | Author) {
        ",monitored_at=CASE WHEN $1 THEN coalesce(monitored_at,now()) ELSE NULL END"
    } else {
        ""
    };
    let sql = format!(
        "UPDATE {} SET {column}=$1,updated_at=now(){extra} WHERE id=ANY($2)",
        kind.table()
    );
    let query = sqlx::query(&sql);
    let query = if let Some(flag) = binding {
        query.bind(flag)
    } else {
        query.bind(data.quality_profile_id)
    };
    let n = query
        .bind(&data.ids)
        .execute(&mut *tx)
        .await
        .map_err(db)?
        .rows_affected();
    tx.commit().await.map_err(db)?;
    Ok(Json(json!({"processed":n,"errors":[]})))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_media_deletion() {
        assert!(
            serde_json::from_value::<Edit>(json!({"action":"delete","ids":[Uuid::new_v4()]}))
                .is_err()
        );
    }
    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
    async fn tag_and_bulk_changes() -> Result<(), sqlx::Error> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
            .await?;
        sqlx::raw_sql("SET search_path=pg_temp,pg_catalog;
            CREATE TEMP TABLE tags (LIKE public.tags INCLUDING DEFAULTS INCLUDING INDEXES);
            CREATE TEMP TABLE media_tags (LIKE public.media_tags INCLUDING DEFAULTS INCLUDING INDEXES);
            ALTER TABLE media_tags ADD FOREIGN KEY (tag_id) REFERENCES tags(id) ON DELETE CASCADE;
            CREATE TEMP TABLE indexer_tags (LIKE public.indexer_tags);
            CREATE TEMP TABLE download_client_tags (LIKE public.download_client_tags);
            CREATE TEMP TABLE movies (LIKE public.movies INCLUDING DEFAULTS);
            CREATE TEMP TABLE tv_shows (LIKE public.tv_shows INCLUDING DEFAULTS);
            CREATE TEMP TABLE artists (LIKE public.artists INCLUDING DEFAULTS);
            CREATE TEMP TABLE authors (LIKE public.authors INCLUDING DEFAULTS);
            CREATE TEMP TABLE albums (LIKE public.albums INCLUDING DEFAULTS);
            CREATE TEMP TABLE books (LIKE public.books INCLUDING DEFAULTS);
            CREATE TEMP TABLE quality_profiles (LIKE public.quality_profiles INCLUDING DEFAULTS);
            INSERT INTO movies(title,created_at) VALUES('Sample',now());
            INSERT INTO quality_profiles(name,cutoff,created_at,media_type) VALUES('Standard',1,now(),'movies')").execute(&pool).await?;
        let id: Uuid = sqlx::query_scalar("SELECT id FROM movies")
            .fetch_one(&pool)
            .await?;
        let profile: Uuid = sqlx::query_scalar("SELECT id FROM quality_profiles")
            .fetch_one(&pool)
            .await?;
        let row = save(pool.clone(), None, "Test").await.unwrap();
        let tag = serde_json::from_value(row.0["id"].clone()).unwrap();
        assert!(save(pool.clone(), None, "test").await.is_err());
        let link = || Batch {
            media_type: Movie,
            media_ids: vec![id],
        };
        assert_eq!(
            links(pool.clone(), tag, link(), true).await.unwrap().0["assigned"],
            1
        );
        assert_eq!(
            links(pool.clone(), tag, link(), true).await.unwrap().0["skipped"],
            1
        );
        assert_eq!(
            show(State(pool.clone()), Path(tag)).await.unwrap().0["media"]["movie"],
            json!([id])
        );
        assert_eq!(
            media(
                State(pool.clone()),
                Path(tag),
                Query(Filter { media_type: None })
            )
            .await
            .unwrap()
            .0[0]["mediaId"],
            json!(id)
        );
        let run = |ids, action| {
            edit(
                State(pool.clone()),
                Extension(Movie),
                Json(Edit {
                    ids,
                    action,
                    quality_profile_id: Some(profile),
                }),
            )
        };
        assert!(run(vec![id, Uuid::nil()], Action::Request).await.is_err());
        assert!(
            !sqlx::query_scalar::<_, bool>("SELECT requested FROM movies")
                .fetch_one(&pool)
                .await?
        );
        for action in [
            Action::Request,
            Action::Monitor,
            Action::UpdateQualityProfile,
        ] {
            assert_eq!(run(vec![id], action).await.unwrap().0["processed"], 1);
        }
        for kind in [Movie, Tvshow, Artist, Author, Album, Book] {
            let rows = catalog(
                State(pool.clone()),
                Query(Browse {
                    media_type: kind,
                    tag_id: Some(tag),
                    search: None,
                    offset: None,
                }),
            )
            .await
            .unwrap()
            .0;
            if kind == Movie {
                assert_eq!(rows["items"][0]["qualityProfile"], "Standard")
            }
        }
        remove(State(pool.clone()), Path(tag)).await.unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM movies")
                .fetch_one(&pool)
                .await?,
            1
        );
        Ok(())
    }
}
