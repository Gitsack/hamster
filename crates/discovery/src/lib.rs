//! Discovery and atomic additions. Members can look titles up, everything else is admin-only. Provider requests always precede writes.
mod collection;
pub use collection::DeckRequest;
mod enrich;
mod owned;
pub use owned::{OwnedTitle, ShowGuide, video_by_id, video_search};
mod providers;
pub use providers::{
    Explore, library_card, movie_by_imdb, recommend, recording_search, tmdb_key, video_genres,
    video_lookup,
};
mod show;
pub use show::alternate_titles;
mod store;

use axum::{
    Extension, Json, Router,
    extract::{Query, State},
    http::StatusCode,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

type Error = (StatusCode, Json<Value>);
fn problem(code: StatusCode, message: &str) -> Error {
    (code, Json(json!({"error":message})))
}
fn bad(message: &str) -> Error {
    problem(StatusCode::UNPROCESSABLE_ENTITY, message)
}
fn duplicate() -> Error {
    problem(StatusCode::CONFLICT, "Already in your library.")
}
fn db(e: sqlx::Error) -> Error {
    if e.as_database_error()
        .is_some_and(|e| e.is_unique_violation())
    {
        return duplicate();
    }
    tracing::error!(%e,"discovery database error");
    problem(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Could not save this title.",
    )
}

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Movies,
    Tvshows,
    Books,
    Albums,
    Authors,
    Artists,
}
use Kind::*;

impl Kind {
    fn media(self) -> &'static str {
        match self {
            Movies => "movies",
            Tvshows => "tv",
            Books | Authors => "books",
            Artists | Albums => "music",
        }
    }
}

#[derive(Deserialize)]
struct Search {
    kind: Kind,
    q: String,
}

#[derive(Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Metadata {
    title: String,
    year: Option<i32>,
    creator: Option<String>,
    creator_id: Option<String>,
    provider_id: Option<String>,
    image: Option<String>,
    overview: Option<String>,
    /// Of a movie, if a lookup of that very movie said so. Searches never do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    imdb_id: Option<String>,
    #[serde(skip)]
    show: Option<show::Details>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Addition {
    kind: Kind,
    root_folder_id: Uuid,
    quality_profile_id: Option<Uuid>,
    #[serde(flatten)]
    data: Metadata,
    #[serde(default)]
    entries: Vec<String>,
    number: Option<i32>,
    #[serde(default)]
    fetch_tracks: bool,
    /// Whose saved default profile applies when the request names none.
    #[serde(skip)]
    requester: Option<Uuid>,
    /// The profile came from the default, not from the request.
    #[serde(skip)]
    defaulted: bool,
}

#[derive(Serialize, Deserialize)]
struct Group {
    number: i32,
    title: String,
    entries: Vec<(i32, String)>,
}

impl Metadata {
    pub fn title(&self) -> &str {
        &self.title
    }
    pub fn year(&self) -> Option<i32> {
        self.year
    }
    pub fn provider_id(&self) -> Option<&str> {
        self.provider_id.as_deref()
    }
    pub fn imdb_id(&self) -> Option<&str> {
        self.imdb_id.as_deref()
    }
    /// Anything that is no IMDb ID counts as none.
    pub fn set_imdb_id(&mut self, id: Option<String>) {
        self.imdb_id = id.filter(|id| is_imdb(id));
    }
}

fn is_imdb(id: &str) -> bool {
    id.strip_prefix("tt")
        .is_some_and(|n| (1..=20).contains(&n.len()) && n.bytes().all(|c| c.is_ascii_digit()))
}

impl Addition {
    fn validate(&mut self) -> Result<(), Error> {
        let d = &mut self.data;
        let imdb = d.imdb_id.take().filter(|_| self.kind == Movies);
        d.set_imdb_id(imdb);
        d.title = d.title.trim().to_owned();
        if let Some(name) = &mut d.creator {
            *name = name.trim().to_owned()
        }
        let valid = |s: &str| {
            !s.trim().is_empty() && s.chars().count() <= 255 && !s.chars().any(char::is_control)
        };
        if !valid(&d.title) || d.year.is_some_and(|y| !(1000..=9999).contains(&y)) {
            return Err(bad("Enter a title and an optional four-digit year."));
        }
        if matches!(self.kind, Albums | Books) && !d.creator.as_deref().is_some_and(valid) {
            return Err(bad("Enter an artist or author."));
        }
        for id in [&d.provider_id, &d.creator_id].into_iter().flatten() {
            let ok = match self.kind {
                Movies | Tvshows => id.parse::<u32>().is_ok_and(|n| n > 0),
                Albums | Artists => Uuid::parse_str(id).is_ok(),
                Books | Authors => {
                    id.len() < 80
                        && (id.starts_with("/works/OL") || id.starts_with("/authors/OL"))
                        && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'/')
                }
            };
            if !ok {
                return Err(bad("Invalid provider identifier."));
            }
        }
        if let Some(image) = &d.image
            && (image.len() > 255
                || ![
                    "https://image.tmdb.org/",
                    "https://covers.openlibrary.org/",
                    "https://coverartarchive.org/",
                ]
                .iter()
                .any(|base| image.starts_with(base)))
        {
            return Err(bad("Invalid cover URL."));
        }
        if self.entries.len() > 500
            || !self.entries.iter().all(|s| valid(s))
            || !(1..=999).contains(&self.number.unwrap_or(1))
        {
            return Err(bad(
                "Enter up to 500 titles with at most 255 characters per line.",
            ));
        }
        Ok(())
    }
}

pub fn router() -> Router<PgPool> {
    Router::new()
        .merge(enrich::router())
        .merge(collection::router())
        .route("/discovery", post(add))
}

/// Title lookup for any signed-in account. It reads provider metadata and never the
/// library, so members can find something to request. Mounted outside the admin routes.
pub fn search_router() -> Router<PgPool> {
    Router::new().route("/discovery/search", get(search))
}

async fn search(
    Extension(user): Extension<hamster_auth::User>,
    State(pool): State<PgPool>,
    Query(s): Query<Search>,
) -> Result<Json<Vec<Metadata>>, Error> {
    let q = s.q.trim();
    if q.is_empty() || q.len() > 256 {
        return Err(bad("Enter a short search term."));
    }
    if !user.is_admin {
        // Approvals cover these four. Artists and authors arrive with an album or book.
        if !matches!(s.kind, Movies | Tvshows | Albums | Books) {
            return Err(problem(
                StatusCode::FORBIDDEN,
                "Members can look up movies, TV shows, albums and books.",
            ));
        }
        if matches!(s.kind, Movies | Tvshows) && tmdb_key(&pool).await.map_err(db)?.is_none() {
            return Err(problem(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Movie and TV search is not set up yet. Ask an administrator to add a TMDB API key.",
            ));
        }
    }
    providers::search(&pool, s.kind, q).await.map(Json)
}

async fn add(
    State(pool): State<PgPool>,
    user: Option<Extension<hamster_auth::User>>,
    Json(mut item): Json<Addition>,
) -> Result<(StatusCode, Json<Value>), Error> {
    item.requester = user.map(|u| u.id);
    let groups = prepare(&pool, &mut item).await?;
    let mut tx = pool.begin().await.map_err(db)?;
    let id = store::insert(&mut tx, &mut item, &groups).await?;
    tx.commit().await.map_err(db)?;
    Ok((StatusCode::CREATED, Json(json!({"id":id}))))
}

async fn prepare(pool: &PgPool, item: &mut Addition) -> Result<Vec<Group>, Error> {
    item.validate()?;
    let groups = if let (Tvshows, Some(id)) = (item.kind, item.data.provider_id.as_deref()) {
        let (groups, raw) = providers::seasons(pool, id).await?;
        item.data.show = Some(show::Details::parse(&raw));
        groups
    } else if item.kind == Albums && item.fetch_tracks && item.entries.is_empty() {
        let id = item
            .data
            .provider_id
            .as_deref()
            .ok_or_else(|| bad("Select an album first."))?;
        providers::tracks(id).await?
    } else if matches!(item.kind, Tvshows | Albums) && !item.entries.is_empty() {
        let number = item.number.unwrap_or(1);
        vec![Group {
            number,
            title: format!("Season {number}"),
            entries: std::mem::take(&mut item.entries)
                .into_iter()
                .enumerate()
                .map(|(i, s)| (i as i32 + 1, s))
                .collect(),
        }]
    } else {
        Vec::new()
    };
    Ok(groups)
}

/// A provider list contains titles rather than complete episode guides. Reuse
/// discovery validation and insertion inside the caller's transaction, without
/// fetching network metadata while holding a database connection.
pub struct ListVideo {
    pub title: String,
    pub year: Option<i32>,
    pub imdb_id: Option<String>,
    pub tmdb_id: Option<String>,
}

/// The positions of the movies that are not in the library yet, by the rules of `import_video`.
/// With a TMDB key, movies with different IMDb IDs are different, whatever they are called.
pub async fn new_movies(pool: &PgPool, videos: &[ListVideo]) -> Result<Vec<usize>, Error> {
    let texts = |pick: fn(&ListVideo) -> Option<String>| videos.iter().map(pick).collect();
    let (titles, tmdb, imdb): (Vec<_>, Vec<_>, Vec<_>) = (
        texts(|v| Some(v.title.trim().to_owned())),
        texts(|v| v.tmdb_id.clone()),
        texts(|v| v.imdb_id.clone()),
    );
    let keyed = tmdb_key(pool).await.map_err(db)?.is_some();
    let new: Vec<i64> = sqlx::query_scalar(
        "SELECT w.n-1 FROM unnest($1::text[],$2::integer[],$3::text[],$4::text[])
            WITH ORDINALITY w(title,year,tmdb,imdb,n)
         WHERE NOT EXISTS(SELECT FROM movies m WHERE m.imdb_id=w.imdb OR m.tmdb_id=w.tmdb
            OR ((w.tmdb IS NULL OR m.tmdb_id IS NULL) AND lower(m.title)=lower(w.title)
                AND m.year IS NOT DISTINCT FROM w.year AND m.kind='movie'
                AND NOT ($5 AND coalesce(m.imdb_id<>w.imdb,false)))) ORDER BY 1",
    )
    .bind(titles)
    .bind(videos.iter().map(|v| v.year).collect::<Vec<_>>())
    .bind(tmdb)
    .bind(imdb)
    .bind(keyed)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    Ok(new.into_iter().map(|n| n as usize).collect())
}

/// None if the library has it already. Unless it is `wanted`, nothing is searched for it.
pub async fn import_video(
    conn: &mut sqlx::PgConnection,
    video: ListVideo,
    is_show: bool,
    root_folder_id: Uuid,
    quality_profile_id: Option<Uuid>,
    wanted: bool,
) -> Result<Option<Uuid>, Error> {
    let kind = if is_show { Tvshows } else { Movies };
    let keyed = tmdb_key(&mut *conn).await.map_err(db)?.is_some();
    let mut addition = Addition {
        kind,
        root_folder_id,
        quality_profile_id,
        data: Metadata {
            title: video.title,
            year: video.year,
            provider_id: video.tmdb_id,
            imdb_id: video.imdb_id.clone().filter(|_| keyed),
            ..Default::default()
        },
        entries: Vec::new(),
        number: None,
        fetch_tracks: false,
        requester: None,
        defaulted: false,
    };
    addition.validate()?;
    let table = if is_show { "tv_shows" } else { "movies" };
    sqlx::query("SELECT pg_advisory_xact_lock(764812329)")
        .execute(&mut *conn)
        .await
        .map_err(db)?;
    if let Some(imdb) = &video.imdb_id
        && sqlx::query_scalar::<_, bool>(&format!(
            "SELECT EXISTS(SELECT FROM {table} WHERE imdb_id=$1)"
        ))
        .bind(imdb)
        .fetch_one(&mut *conn)
        .await
        .map_err(db)?
    {
        return Ok(None);
    }
    let id = match store::insert(conn, &mut addition, &[]).await {
        Err((StatusCode::CONFLICT, _)) => return Ok(None),
        result => result?,
    };
    if let Some(imdb) = video.imdb_id {
        sqlx::query(&format!("UPDATE {table} SET imdb_id=$1 WHERE id=$2"))
            .bind(imdb)
            .bind(id)
            .execute(&mut *conn)
            .await
            .map_err(db)?;
    }
    if !wanted {
        collection::leave_alone(conn, kind, id).await?;
    }
    Ok(Some(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::postgres::PgPoolOptions;
    #[test]
    fn rejects_invalid_provider_ids_and_covers() {
        for fields in [
            json!({"providerId":"../1"}),
            json!({"image":"file:///bad"}),
            json!({"entries":[""]}),
        ] {
            let mut data = json!({"kind":"tvshows","title":"Test","rootFolderId":Uuid::nil()});
            data.as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            assert!(
                serde_json::from_value::<Addition>(data)
                    .unwrap()
                    .validate()
                    .is_err()
            );
        }
    }

    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
    async fn manual_additions_use_the_migrated_schema() -> Result<(), sqlx::Error> {
        let db = PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
            .await?;
        sqlx::query("SET search_path TO pg_temp, pg_catalog")
            .execute(&db)
            .await?;
        for name in [
            "root_folders",
            "quality_profiles",
            "movies",
            "tv_shows",
            "seasons",
            "episodes",
            "books",
            "authors",
            "albums",
            "artists",
            "tracks",
        ] {
            sqlx::query(&format!(
                "CREATE TEMP TABLE {name} (LIKE public.{name} INCLUDING DEFAULTS INCLUDING INDEXES)"
            ))
            .execute(&db)
            .await?;
        }
        let root:Uuid=sqlx::query_scalar("INSERT INTO root_folders(name,path,created_at) VALUES('Library','/test',now()) RETURNING id").fetch_one(&db).await?;
        // An addition without a profile gets the default, never null.
        let any:Uuid=sqlx::query_scalar("INSERT INTO quality_profiles(name,cutoff,created_at) VALUES('Any',1,now()) RETURNING id").fetch_one(&db).await?;
        let hd:Uuid=sqlx::query_scalar("INSERT INTO quality_profiles(name,media_type,cutoff,created_at) VALUES('HD','movies',2,now()) RETURNING id").fetch_one(&db).await?;
        for kind in [Movies, Tvshows, Artists, Albums, Authors, Books] {
            let mut data = json!({"kind":kind,"rootFolderId":root,"title":"Test","year":2024,"creator":"Test"});
            if matches!(kind, Tvshows | Albums) {
                data["entries"] = json!(["Pilot", "Home"])
            }
            let (status, _) = add(
                State(db.clone()),
                None,
                Json(serde_json::from_value(data.clone()).unwrap()),
            )
            .await
            .unwrap();
            assert_eq!(status, StatusCode::CREATED);
            assert_eq!(
                add(
                    State(db.clone()),
                    None,
                    Json(serde_json::from_value(data).unwrap())
                )
                .await
                .unwrap_err()
                .0,
                StatusCode::CONFLICT
            );
        }
        for (table, profile) in [
            ("movies", hd),
            ("tv_shows", any),
            ("artists", any),
            ("authors", any),
        ] {
            assert_eq!(
                sqlx::query_scalar::<_, Vec<Option<Uuid>>>(&format!(
                    "SELECT array_agg(quality_profile_id) FROM {table}"
                ))
                .fetch_one(&db)
                .await?,
                [Some(profile)],
                "{table}"
            );
        }
        // An explicit choice is kept.
        let (_, Json(chosen)) = add(
            State(db.clone()),
            None,
            Json(
                serde_json::from_value(json!({"kind":Movies,"rootFolderId":root,"title":"Chosen","qualityProfileId":any}))
                    .unwrap(),
            ),
        )
        .await
        .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, Option<Uuid>>(
                "SELECT quality_profile_id FROM movies WHERE id=$1"
            )
            .bind(Uuid::deserialize(&chosen["id"]).unwrap())
            .fetch_one(&db)
            .await?,
            Some(any)
        );
        for (table, n) in [
            ("episodes", 2),
            ("tracks", 2),
            ("artists", 1),
            ("authors", 1),
        ] {
            assert_eq!(
                sqlx::query_scalar::<_, i64>(&format!("SELECT count(*) FROM {table}"))
                    .fetch_one(&db)
                    .await?,
                n
            );
        }
        // An existing creator without a profile is not rewritten by a defaulted addition.
        sqlx::query("INSERT INTO artists(name,sort_name,root_folder_id,created_at) VALUES('Legacy','legacy',$1,now())")
            .bind(root)
            .execute(&db)
            .await?;
        let (status, _) = add(
            State(db.clone()),
            None,
            Json(
                serde_json::from_value(json!({"kind":Albums,"rootFolderId":root,"title":"Old Songs","creator":"Legacy"}))
                    .unwrap(),
            ),
        )
        .await
        .unwrap();
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(
            sqlx::query_scalar::<_, Option<Uuid>>(
                "SELECT quality_profile_id FROM artists WHERE name='Legacy'"
            )
            .fetch_one(&db)
            .await?,
            None
        );
        db.close().await;
        Ok(())
    }
}
