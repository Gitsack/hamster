//! The shared missing library, distinct from private feedback.
use super::*;
use axum::extract::Query;
use serde::Deserialize;

#[derive(Deserialize)]
struct Page {
    page: Option<i64>,
    limit: Option<i64>,
}

const MOVIES: &str = "SELECT m.id,m.added_at AS sort,json_build_object(
    'id',m.id,'tmdbId',m.tmdb_id,'title',m.title,'year',m.year,'posterUrl',m.poster_url,
    'releaseDate',m.release_date) AS item
    FROM movies m WHERE m.requested AND NOT m.has_file";
const EPISODES: &str = "SELECT e.id,e.created_at AS sort,json_build_object(
    'id',e.id,'title',e.title,'seasonNumber',e.season_number,'episodeNumber',e.episode_number,
    'tvShowId',t.id,'tvShowTitle',t.title,'posterUrl',t.poster_url,'airDate',e.air_date) AS item
    FROM episodes e JOIN tv_shows t ON t.id=e.tv_show_id WHERE e.requested AND NOT e.has_file";
const BOOKS:&str="SELECT b.id,b.created_at AS sort,json_build_object(
    'id',b.id,'title',b.title,'authorId',a.id,'authorName',a.name,'openlibraryId',b.openlibrary_id,
    'releaseDate',b.release_date,'coverUrl',b.cover_url,'seriesName',b.series_name,'seriesPosition',b.series_position) AS item
    FROM books b JOIN authors a ON a.id=b.author_id WHERE b.requested AND NOT b.has_file";
const ALBUMS:&str="SELECT a.id,a.release_date AS sort,json_build_object(
    'id',a.id,'title',a.title,'artistId',ar.id,'artistName',ar.name,'musicbrainzId',a.musicbrainz_id,
    'releaseDate',a.release_date,'albumType',a.album_type,'imageUrl',a.image_url,
    'trackCount',(SELECT count(*) FROM tracks t WHERE t.album_id=a.id)) AS item
    FROM albums a JOIN artists ar ON ar.id=a.artist_id WHERE a.requested
    AND NOT EXISTS(SELECT FROM track_files f WHERE f.album_id=a.id)";

pub fn router() -> Router<PgPool> {
    let mut routes = Router::new().route("/missing", get(combined));
    for (path, sql) in [
        ("/movies/requested", MOVIES),
        ("/tvshows/requested", EPISODES),
        ("/albums/requested", ALBUMS),
        ("/albums/wanted", ALBUMS),
        ("/books/requested", BOOKS),
    ] {
        routes = routes.route(
            path,
            get(
                move |_: Extension<User>, State(pool): State<PgPool>, Query(page): Query<Page>| {
                    load(pool, sql, page)
                },
            ),
        );
    }
    routes
}

async fn load(pool: PgPool, sql: &str, page: Page) -> Reply {
    let count = page.limit.unwrap_or(50).clamp(1, 100);
    let current = page.page.unwrap_or(1).clamp(1, 1_000_000);
    let query=format!("WITH missing AS NOT MATERIALIZED ({sql})
        SELECT (SELECT count(*) FROM missing),coalesce(json_agg(item ORDER BY sort DESC NULLS LAST,id),'[]'::json)
        FROM (SELECT * FROM missing ORDER BY sort DESC NULLS LAST,id LIMIT $1 OFFSET $2) p");
    let (total, rows) = sqlx::query_as::<_, (i64, Value)>(&query)
        .bind(count)
        .bind((current - 1) * count)
        .fetch_one(&pool)
        .await
        .map_err(db)?;
    Ok(Json(
        json!({"data":rows,"meta":{"total":total,"perPage":count,"currentPage":current,"lastPage":((total+count-1)/count).max(1)}}),
    ))
}

#[derive(Deserialize)]
struct Filter {
    sections: String,
    q: String,
    sort: String,
    offset: u32,
}

async fn combined(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Query(filter): Query<Filter>,
) -> Reply {
    if filter.q.len() > 800 || filter.sections.len() > 100 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut page = sqlx::query_scalar::<_, Value>(include_str!("missing.sql"))
        .bind(filter.sections.split(',').collect::<Vec<_>>())
        .bind(filter.q.trim())
        .bind(filter.sort)
        .bind(i64::from(filter.offset))
        .fetch_one(&pool)
        .await
        .map_err(db)?;
    // Search results name releases, indexers and clients. Only administrators see those, and
    // what one of them paused.
    if !user.is_admin {
        for row in page["items"].as_array_mut().into_iter().flatten() {
            row["search"] = Value::Null;
            row["paused"] = Value::Null;
        }
    }
    Ok(Json(page))
}
