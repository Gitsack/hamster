use super::*;
use axum::{Extension, extract::Path};
use sqlx::PgConnection;
mod related;

type Reply = Result<Json<Value>, Error>;

pub fn router() -> Router<PgPool> {
    let mut r = Router::new()
        .route("/discovery/{kind}/{id}", get(status))
        .route("/artists/{id}/albums", get(related::albums))
        .route("/albums/{id}/tracks", get(related::tracks))
        .route("/authors/{id}/works", get(related::works));
    for (name, kind) in [
        ("movies", Movies),
        ("tvshows", Tvshows),
        ("albums", Albums),
        ("artists", Artists),
        ("books", Books),
        ("authors", Authors),
    ] {
        for action in ["enrich", "refresh"] {
            let handler = post(update).layer(Extension((kind, action == "refresh")));
            r = r.route(&format!("/{name}/{{id}}/{action}"), handler);
        }
    }
    r
}

pub(super) fn columns(kind: Kind) -> (&'static str, &'static str) {
    match kind {
        Movies => ("movies", "tmdb_id"),
        Tvshows => ("tv_shows", "tmdb_id"),
        Albums => ("albums", "musicbrainz_release_group_id"),
        Artists => ("artists", "musicbrainz_id"),
        Authors => ("authors", "openlibrary_id"),
        Books => ("books", "openlibrary_id"),
    }
}

// IDs are interpolated only after canonicalization into a provider-specific shape.
pub(super) fn canonical(kind: Kind, raw: &str) -> Result<String, Error> {
    let invalid = || bad("Invalid provider identifier.");
    match kind {
        Movies | Tvshows => raw
            .parse::<u32>()
            .ok()
            .filter(|n| *n > 0)
            .map(|n| n.to_string())
            .ok_or_else(invalid),
        Albums | Artists => Uuid::parse_str(raw)
            .map(|id| id.to_string())
            .map_err(|_| invalid()),
        Books | Authors => {
            let (prefix, suffix) = if kind == Books {
                ("/works/", "W")
            } else {
                ("/authors/", "A")
            };
            let key = raw.strip_prefix(prefix).unwrap_or(raw);
            let digits = key
                .strip_prefix("OL")
                .and_then(|s| s.strip_suffix(suffix))
                .ok_or_else(invalid)?;
            if digits.is_empty() || digits.len() > 20 || !digits.bytes().all(|c| c.is_ascii_digit())
            {
                return Err(invalid());
            }
            Ok(format!("{prefix}{key}"))
        }
    }
}

async fn current(pool: &PgPool, kind: Kind, id: Uuid) -> Result<Option<String>, Error> {
    let (table, key) = columns(kind);
    // These providers know nothing about comics, audiobooks or music videos.
    let own = match kind {
        Movies => " AND kind='movie'",
        Books => " AND kind='ebook'",
        Authors => " AND kind='author'",
        _ => "",
    };
    sqlx::query_scalar(&format!(
        "SELECT nullif({key}::text,'') FROM {table} WHERE id=$1{own}"
    ))
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(db)?
    .ok_or_else(|| problem(StatusCode::NOT_FOUND, "Title not found."))
}
async fn status(State(pool): State<PgPool>, Path((kind, id)): Path<(Kind, Uuid)>) -> Reply {
    Ok(Json(json!({"providerId":current(&pool,kind,id).await?})))
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Options {
    provider_id: Option<String>,
    sync: Option<bool>,
}

async fn update(
    Extension((kind, refresh)): Extension<(Kind, bool)>,
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    body: Option<Json<Options>>,
) -> Reply {
    let opts = body.map(|v| v.0).unwrap_or_default();
    let before = current(&pool, kind, id).await?;
    let source = canonical(
        kind,
        opts.provider_id
            .as_deref()
            .or(before.as_deref())
            .ok_or_else(|| bad("Choose a provider match first."))?,
    )?;
    if let Some(raw) = &before
        && canonical(kind, raw)? != source
    {
        return Err(bad("This item already has a different provider ID."));
    }
    let raw = providers::metadata(&pool, kind, &source, false).await?;
    let groups = match (kind, opts.sync.unwrap_or(refresh)) {
        (Tvshows, true) => providers::seasons(&pool, &source).await?.0,
        (Albums, true) => providers::tracks(&source).await?,
        _ => vec![],
    };
    let mut tx = pool.begin().await.map_err(db)?;
    let count = apply(&mut tx, kind, id, before.as_deref(), &source, raw, &groups).await?;
    tx.commit().await.map_err(db)?;
    Ok(Json(json!({"id":id,"providerId":source,"added":count})))
}

fn fields(kind: Kind, source: &str, v: &Value) -> Result<Value, Error> {
    let mut out = json!({});
    match kind {
        Movies | Tvshows => {
            if v["id"].as_u64().map(|n| n.to_string()).as_deref() != Some(source) {
                return Err(bad("TMDB returned a different title."));
            }
            out["date"] = v[if kind == Movies {
                "release_date"
            } else {
                "first_air_date"
            }]
            .clone();
            out["original"] = v[if kind == Movies {
                "original_title"
            } else {
                "original_name"
            }]
            .clone();
            out["language"] = v["original_language"].clone();
            out["overview"] = v["overview"].clone();
            for (field, key, size) in [
                ("poster", "poster_path", "w500"),
                ("backdrop", "backdrop_path", "original"),
            ] {
                if let Some(path) = v[key].as_str().filter(|p| p.starts_with('/')) {
                    out[field] = json!(format!("https://image.tmdb.org/t/p/{size}{path}"));
                }
            }
            if let Some(genres) = v["genres"].as_array() {
                out["genres"] = json!(
                    genres
                        .iter()
                        .filter_map(|g| g["name"].as_str())
                        .take(30)
                        .collect::<Vec<_>>()
                );
            }
            out["runtime"] = if kind == Movies {
                v["runtime"].clone()
            } else {
                v["episode_run_time"][0].clone()
            };
            out["network"] = v["networks"][0]["name"].clone();
            out["rating"] = v["vote_average"].clone();
            out["votes"] = v["vote_count"].clone();
            out["status"] = v["status"].clone();
            out["imdb"] = v["imdb_id"].clone();
        }
        Books | Authors => {
            if v["key"].as_str() != Some(source) {
                return Err(bad("Open Library returned a different title."));
            }
            let desc = &v[if kind == Authors {
                "bio"
            } else {
                "description"
            }];
            out["overview"] = json!(desc.as_str().or_else(|| desc["value"].as_str()));
            let (ids, path) = if kind == Authors {
                ("photos", "a")
            } else {
                ("covers", "b")
            };
            if let Some(n) = v[ids][0].as_u64() {
                out["image"] = json!(format!(
                    "https://covers.openlibrary.org/{path}/id/{n}-L.jpg"
                ));
            }
            if kind == Books
                && let Some(genres) = v["subjects"].as_array()
            {
                out["genres"] = json!(
                    genres
                        .iter()
                        .filter_map(Value::as_str)
                        .take(20)
                        .collect::<Vec<_>>()
                );
            }
        }
        Albums | Artists => {
            if v["id"].as_str() != Some(source) {
                return Err(bad("MusicBrainz returned a different record."));
            }
            if kind == Artists {
                out["country"] = v["country"].clone();
                out["type"] = v["type"].clone();
                out["disambiguation"] = v["disambiguation"].clone();
                out["ended"] = v["life-span"]["ended"].clone();
            } else {
                out["image"] = json!(format!(
                    "https://coverartarchive.org/release-group/{source}/front-500"
                ));
                out["date"] = v["first-release-date"].clone();
                out["type"] = json!(v["primary-type"].as_str().map(str::to_ascii_lowercase));
            }
        }
    }
    Ok(out)
}

async fn apply(
    conn: &mut PgConnection,
    kind: Kind,
    id: Uuid,
    before: Option<&str>,
    source: &str,
    raw: Value,
    groups: &[Group],
) -> Result<u64, Error> {
    let data = fields(kind, source, &raw)?;
    let (table, key) = columns(kind);
    let extra=match kind{
        Movies|Tvshows=>{
            let (date,other)=if kind==Movies{("release_date","imdb_id=coalesce($3::jsonb->>'imdb',imdb_id)")}else{("first_aired","network=coalesce(left($3::jsonb->>'network',255),network)")};
            format!("{date}=coalesce(nullif($3::jsonb->>'date','')::date,{date}),
            year=coalesce(extract(year FROM nullif($3::jsonb->>'date','')::date)::integer,year),
            original_title=coalesce(left($3::jsonb->>'original',255),original_title),
            original_language=coalesce(left($3::jsonb->>'language',10),original_language),
            status=coalesce($3::jsonb->>'status',status),overview=coalesce(nullif($3::jsonb->>'overview',''),overview),
            rating=coalesce(($3::jsonb->>'rating')::real,rating),votes=coalesce(($3::jsonb->>'votes')::integer,votes),
            runtime=coalesce(($3::jsonb->>'runtime')::integer,runtime),genres=coalesce(($3::jsonb->'genres')::json,genres),
            poster_url=coalesce($3::jsonb->>'poster',poster_url),backdrop_url=coalesce($3::jsonb->>'backdrop',backdrop_url),{other}")
        }
        Books=>"overview=coalesce(nullif($3::jsonb->>'overview',''),overview),cover_url=coalesce($3::jsonb->>'image',cover_url),
            genres=coalesce(($3::jsonb->'genres')::json,genres)".to_owned(),
        Authors=>"overview=coalesce(nullif($3::jsonb->>'overview',''),overview),image_url=coalesce($3::jsonb->>'image',image_url)".to_owned(),
        Artists=>"country=coalesce(left($3::jsonb->>'country',3),country),artist_type=coalesce(left($3::jsonb->>'type',100),artist_type),
            disambiguation=coalesce($3::jsonb->>'disambiguation',disambiguation),
            status=CASE ($3::jsonb->>'ended')::boolean WHEN true THEN 'ended' WHEN false THEN 'continuing' ELSE status END".to_owned(),
        Albums=>"image_url=coalesce($3::jsonb->>'image',image_url),
            album_type=CASE WHEN $3::jsonb->>'type' IN ('album','single','ep') THEN $3::jsonb->>'type' ELSE album_type END,
            release_date=CASE WHEN length($3::jsonb->>'date')=10 THEN ($3::jsonb->>'date')::date ELSE release_date END".to_owned(),
    };
    let cast = if matches!(kind, Artists | Albums) {
        "uuid"
    } else {
        "text"
    };
    let sql = format!(
        "UPDATE {table} SET {key}=$2::text::{cast},updated_at=now(),{extra}
        WHERE id=$1 AND nullif({key}::text,'') IS NOT DISTINCT FROM $4::text"
    );
    if kind == Tvshows {
        super::show::Details::parse(&raw).save(conn, id).await?;
    }
    let changed = sqlx::query(&sql)
        .bind(id)
        .bind(source)
        .bind(data)
        .bind(before)
        .execute(&mut *conn)
        .await
        .map_err(db)?;
    if changed.rows_affected() != 1 {
        return Err(problem(
            StatusCode::CONFLICT,
            "Title changed. Reload and retry.",
        ));
    }
    let mut count = 0;
    for group in groups {
        let (numbers, titles): (Vec<_>, Vec<_>) = group.entries.iter().cloned().unzip();
        let written = if kind == Tvshows {
            let season: Uuid = sqlx::query_scalar(
                "INSERT INTO seasons(tv_show_id,season_number,title,created_at)
                VALUES($1,$2,left($3,255),now()) ON CONFLICT(tv_show_id,season_number)
                DO UPDATE SET title=coalesce(seasons.title,excluded.title) RETURNING id",
            )
            .bind(id)
            .bind(group.number)
            .bind(&group.title)
            .fetch_one(&mut *conn)
            .await
            .map_err(db)?;
            let inserted=sqlx::query("INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,created_at)
                SELECT $1,$2,$3,n,left(title,255),now() FROM unnest($4::integer[],$5::text[]) x(n,title)
                ON CONFLICT(tv_show_id,season_number,episode_number) DO NOTHING")
                .bind(id).bind(season).bind(group.number).bind(numbers).bind(titles).execute(&mut *conn).await.map_err(db)?;
            sqlx::query("UPDATE seasons SET episode_count=(SELECT count(*) FROM episodes WHERE season_id=$1) WHERE id=$1").bind(season).execute(&mut *conn).await.map_err(db)?;
            inserted
        } else {
            sqlx::query("INSERT INTO tracks(album_id,disc_number,track_number,title,created_at)
                SELECT $1,$2,n,title,now() FROM unnest($3::integer[],$4::text[]) x(n,title)
                WHERE NOT EXISTS(SELECT FROM tracks t WHERE t.album_id=$1 AND t.disc_number=$2 AND t.track_number=n)")
                .bind(id).bind(group.number).bind(numbers).bind(titles).execute(&mut *conn).await.map_err(db)?
        };
        count += written.rows_affected();
    }
    if kind == Tvshows && !groups.is_empty() {
        sqlx::query("UPDATE tv_shows SET season_count=(SELECT count(*) FROM seasons WHERE tv_show_id=$1 AND season_number>0),
            episode_count=(SELECT count(*) FROM episodes WHERE tv_show_id=$1) WHERE id=$1").bind(id).execute(conn).await.map_err(db)?;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::Connection;

    #[test]
    fn only_provider_specific_keys() {
        assert_eq!(canonical(Books, "OL5W").unwrap(), "/works/OL5W");
        assert!(canonical(Authors, "/works/OL5W").is_err());
        assert!(canonical(Authors, "OL123/../../xA").is_err());
        assert!(canonical(Artists, "OL5W").is_err());
        assert!(canonical(Tvshows, "-2").is_err());
        assert!(fields(Movies, "2", &json!({"id":3})).is_err());
    }

    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
    async fn applies_fixtures_without_replacing_files_or_requests() -> Result<(), sqlx::Error> {
        let mut db = PgConnection::connect(&std::env::var("TEST_DATABASE_URL").unwrap()).await?;
        let mut tx = db.begin().await?;
        sqlx::query("SET LOCAL search_path TO pg_temp, pg_catalog")
            .execute(&mut *tx)
            .await?;
        for name in [
            "movies", "tv_shows", "seasons", "episodes", "books", "authors", "artists", "albums",
            "tracks",
        ] {
            sqlx::query(&format!(
                "CREATE TEMP TABLE {name} (LIKE public.{name} INCLUDING DEFAULTS INCLUDING INDEXES)"
            ))
            .execute(&mut *tx)
            .await?;
        }
        let id = Uuid::new_v4();
        for statement in [
            "INSERT INTO movies(id,title,has_file,requested,created_at) VALUES($1,'Local',true,true,now())",
            "INSERT INTO tv_shows(id,title,created_at) VALUES($1,'Local',now())",
            "INSERT INTO authors(id,name,created_at) VALUES($1,'Writer',now())",
            "INSERT INTO books(id,author_id,title,created_at) VALUES($1,$1,'Book',now())",
            "INSERT INTO artists(id,name,created_at) VALUES($1,'Artist',now())",
            "INSERT INTO albums(id,artist_id,title,created_at) VALUES($1,$1,'Album',now())",
        ] {
            sqlx::query(statement).bind(id).execute(&mut *tx).await?;
        }
        let mb = id.to_string();
        let groups = vec![Group {
            number: 1,
            title: "One".into(),
            entries: vec![(1, "First".into()), (2, "Second".into())],
        }];
        for (kind, key, raw) in [
            (
                Movies,
                "22",
                json!({"id":22,"overview":"Details","genres":[{"name":"Drama"}],"release_date":"1979-01-01"}),
            ),
            (
                Tvshows,
                "23",
                json!({"id":23,"first_air_date":"1990-02-14","networks":[{"name":"Channel"}]}),
            ),
            (
                Albums,
                mb.as_str(),
                json!({"id":mb,"primary-type":"EP","first-release-date":"1990-02-01"}),
            ),
            (
                Artists,
                mb.as_str(),
                json!({"id":mb,"country":"AT","life-span":{"ended":false}}),
            ),
            (
                Authors,
                "/authors/OL6A",
                json!({"key":"/authors/OL6A","bio":{"value":"Biography"}}),
            ),
            (
                Books,
                "/works/OL3W",
                json!({"key":"/works/OL3W","subjects":["Space"],"covers":[123]}),
            ),
        ] {
            let parts = if matches!(kind, Albums | Tvshows) {
                groups.as_slice()
            } else {
                &[]
            };
            assert_eq!(
                apply(&mut tx, kind, id, None, key, raw.clone(), parts)
                    .await
                    .unwrap(),
                if parts.is_empty() { 0 } else { 2 }
            );
            assert_eq!(
                apply(&mut tx, kind, id, Some(key), key, raw, parts)
                    .await
                    .unwrap(),
                0
            );
        }
        assert!(sqlx::query_scalar::<_,bool>("SELECT has_file AND requested AND title='Local' AND year=1979 AND overview='Details' FROM movies").fetch_one(&mut *tx).await?);
        assert!(
            sqlx::query_scalar::<_, bool>(
                "SELECT network='Channel' AND episode_count=2 FROM tv_shows"
            )
            .fetch_one(&mut *tx)
            .await?
        );
        assert_eq!(
            sqlx::query_scalar::<_, String>("SELECT overview FROM authors")
                .fetch_one(&mut *tx)
                .await?,
            "Biography"
        );
        tx.rollback().await
    }
}
