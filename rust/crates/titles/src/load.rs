use super::{Episode, Identity, Issue, Series};
use serde_json::Value;
use sqlx::PgConnection;
use std::collections::HashMap;
use uuid::Uuid;

/// Count an episode across all regular seasons. Some TMDB guides continue the
/// numbering in later seasons, others restart at one. Return NULL instead of a
/// wrong number if an earlier season is missing from the library.
pub fn absolute_sql(e: &str) -> String {
    format!(
        "(WITH guide AS (
            SELECT x.season_number AS n, max(x.episode_number) AS last,
                greatest(count(*),max(coalesce(z.episode_count,0))) AS size
            FROM episodes x LEFT JOIN seasons z ON z.id=x.season_id
            WHERE x.tv_show_id={e}.tv_show_id AND x.season_number>0 GROUP BY x.season_number)
        SELECT (CASE WHEN {e}.season_number<1
                OR (SELECT count(*) FROM guide WHERE n<{e}.season_number)<>{e}.season_number-1 THEN NULL
            WHEN {e}.season_number>1 AND this.last>this.size THEN {e}.episode_number
            ELSE {e}.episode_number+coalesce((SELECT sum(least(last,size)) FROM guide WHERE n<{e}.season_number),0)
            END)::integer FROM guide this WHERE this.n={e}.season_number)"
    )
}

type Row = (
    Uuid,
    String,
    Option<String>,
    Option<Value>,
    i32,
    i32,
    Option<i32>,
);

/// Older databases hold some JSON columns as an encoded string.
fn names(raw: Value) -> Vec<String> {
    let raw = match raw.as_str() {
        Some(text) => serde_json::from_str(text).unwrap_or_default(),
        None => raw,
    };
    raw.as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}

/// Identities for items whose releases need more than a title check. `media`
/// is the stored library name. Other items are absent from the result.
pub async fn identities(
    conn: &mut PgConnection,
    media: &str,
    ids: &[Uuid],
) -> Result<HashMap<Uuid, Identity>, sqlx::Error> {
    let mut found = HashMap::new();
    match media {
        "tv" => {
            let sql = format!(
                "SELECT e.id,t.title,t.original_title,t.alternate_titles,
                    e.season_number,e.episode_number,{}
                FROM episodes e JOIN tv_shows t ON t.id=e.tv_show_id
                WHERE e.id=ANY($1) AND t.series_type='anime'",
                absolute_sql("e")
            );
            for (id, title, original, alternate, season, episode, absolute) in
                sqlx::query_as::<_, Row>(&sql)
                    .bind(ids)
                    .fetch_all(conn)
                    .await?
            {
                let mut titles = vec![title];
                titles.extend(original);
                titles.extend(alternate.map(names).unwrap_or_default());
                found.insert(
                    id,
                    Identity::Anime(Episode {
                        titles,
                        season,
                        episode,
                        absolute,
                    }),
                );
            }
        }
        "books" => {
            for (id, kind, series, title, issue) in
                sqlx::query_as::<_, (Uuid, String, String, String, Option<String>)>(
                    "SELECT b.id,b.kind,a.name,b.title,b.issue FROM books b JOIN authors a ON a.id=b.author_id
                     WHERE b.id=ANY($1) AND b.kind<>'ebook'",
                )
                .bind(ids)
                .fetch_all(conn)
                .await?
            {
                let identity = match Series::parse(&kind) {
                    Some(kind) => issue
                        .and_then(|raw| Issue::parse(kind, &raw))
                        .map(|issue| Identity::Issue {
                            series: issue,
                            title: series,
                        }),
                    None => Some(Identity::Audiobook {
                        author: series,
                        title,
                    }),
                };
                if let Some(identity) = identity {
                    found.insert(id, identity);
                }
            }
        }
        "movies" => {
            for (id, title) in sqlx::query_as::<_, (Uuid, String)>(
                "SELECT id,title FROM movies WHERE id=ANY($1) AND kind='music_video'",
            )
            .bind(ids)
            .fetch_all(conn)
            .await?
            {
                found.insert(id, Identity::MusicVideo { title });
            }
        }
        _ => (),
    }
    Ok(found)
}

pub async fn identity(
    conn: &mut PgConnection,
    media: &str,
    id: Uuid,
) -> Result<Option<Identity>, sqlx::Error> {
    Ok(identities(conn, media, &[id]).await?.remove(&id))
}
