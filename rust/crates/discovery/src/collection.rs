//! Collection aliases for the original clients. No implicit download dispatch.
use super::*;
use axum::{Extension, extract::Path, routing::delete};
use enrich::{canonical, columns};
use std::collections::BTreeMap;

pub(super) fn router() -> Router<PgPool> {
    let mut router = Router::new();
    for (name, kind) in [
        ("movies", Movies),
        ("tvshows", Tvshows),
        ("artists", Artists),
        ("albums", Albums),
        ("authors", Authors),
        ("books", Books),
    ] {
        router = router
            .route(&format!("/{name}"), post(create).layer(Extension(kind)))
            .route(
                &format!("/{name}/{{id}}"),
                delete(remove).layer(Extension(kind)),
            );
    }
    router
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Input {
    #[serde(alias = "name")]
    title: Option<String>,
    year: Option<i32>,
    overview: Option<String>,
    #[serde(alias = "posterUrl", alias = "coverUrl", alias = "imageUrl")]
    image: Option<String>,
    tmdb_id: Option<Value>,
    musicbrainz_id: Option<String>,
    openlibrary_id: Option<String>,
    provider_id: Option<String>,
    #[serde(alias = "artistName", alias = "authorName")]
    creator: Option<String>,
    #[serde(alias = "artistMusicbrainzId", alias = "authorKey")]
    creator_id: Option<String>,
    #[serde(alias = "artistId")]
    author_id: Option<Uuid>,
    root_folder_id: Option<Uuid>,
    quality_profile_id: Option<Uuid>,
    monitored: Option<bool>,
    requested: Option<bool>,
    selected_episodes: Option<BTreeMap<i32, Vec<i32>>>,
    selected_seasons: Option<Vec<i32>>,
    entries: Vec<String>,
    number: Option<i32>,
    fetch_tracks: bool,
    song: Option<Value>,
}

impl Input {
    fn source(&self, kind: Kind) -> Result<Option<String>, Error> {
        let id = match kind {
            Movies | Tvshows => self.tmdb_id.as_ref().map(|value| {
                value
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| value.to_string())
            }),
            Authors | Books => self.openlibrary_id.clone(),
            Albums | Artists => self.musicbrainz_id.clone(),
        };
        id.as_deref()
            .or(self.provider_id.as_deref())
            .map(|v| canonical(kind, v))
            .transpose()
    }

    async fn resolve_creator(&mut self, pool: &PgPool, kind: Kind) -> Result<(), Error> {
        let parent = match kind {
            Books => Authors,
            Albums => Artists,
            _ => return Ok(()),
        };
        let (table, key) = columns(parent);
        let source = self
            .creator_id
            .as_deref()
            .map(|v| canonical(parent, v))
            .transpose()?;
        let existing = sqlx::query_as::<_, (String, Option<String>, Option<Uuid>)>(&format!(
            "SELECT name,{key}::text,root_folder_id FROM {table}
             WHERE id=$1 OR ($1::uuid IS NULL AND {key}::text=$2)"
        ))
        .bind(self.author_id)
        .bind(&source)
        .fetch_optional(pool)
        .await
        .map_err(db)?;
        if let Some((name, external, root)) = existing {
            if source.is_some() && external.is_some() && source != external {
                return Err(bad("Creator identifiers do not match."));
            }
            self.creator = Some(name);
            self.creator_id = external.or(source);
            self.root_folder_id = self.root_folder_id.or(root);
        } else if self.author_id.is_some() {
            return Err(bad("Creator not found."));
        } else {
            if self.creator.is_none()
                && let Some(id) = &source
            {
                self.creator = providers::metadata(parent, id, false).await?["name"]
                    .as_str()
                    .map(str::to_owned);
            }
            self.creator_id = source;
        }
        Ok(())
    }

    async fn addition(
        &mut self,
        pool: &PgPool,
        kind: Kind,
        provider_id: Option<String>,
    ) -> Result<Addition, Error> {
        if self.title.is_none()
            && matches!(kind, Artists | Albums | Authors)
            && let Some(id) = &provider_id
        {
            let raw = providers::metadata(kind, id, false).await?;
            if kind == Albums {
                self.title = raw["title"].as_str().map(str::to_owned);
                let artist = &raw["artist-credit"][0];
                if self.creator_id.is_none() && self.author_id.is_none() {
                    self.creator_id = artist["artist"]["id"].as_str().map(str::to_owned);
                }
                if artist["artist"]["id"].as_str() == self.creator_id.as_deref() {
                    self.creator = artist["artist"]["name"].as_str().map(str::to_owned);
                }
            } else {
                self.title = raw["name"].as_str().map(str::to_owned);
            }
        }
        self.resolve_creator(pool, kind).await?;
        let root_folder_id = if let Some(root) = self.root_folder_id {
            root
        } else {
            let roots = sqlx::query_scalar::<_, Uuid>(
                "SELECT id FROM root_folders WHERE media_type IS NULL OR media_type=$1 LIMIT 2",
            )
            .bind(kind.media())
            .fetch_all(pool)
            .await
            .map_err(db)?;
            let [root] = roots.as_slice() else {
                return Err(bad("Choose a library folder."));
            };
            *root
        };
        Ok(Addition {
            kind,
            root_folder_id,
            quality_profile_id: self.quality_profile_id,
            data: Metadata {
                title: self.title.take().unwrap_or_default(),
                year: self.year,
                provider_id,
                creator: self.creator.take(),
                creator_id: self.creator_id.take(),
                image: self.image.take(),
                overview: self.overview.take(),
            },
            entries: std::mem::take(&mut self.entries),
            number: self.number,
            fetch_tracks: self.fetch_tracks,
        })
    }

    async fn configure(
        &self,
        conn: &mut sqlx::PgConnection,
        kind: Kind,
        id: Uuid,
    ) -> Result<Value, Error> {
        let table = columns(kind).0;
        let requested = self.requested.unwrap_or(true);
        let person = matches!(kind, Authors | Artists);
        let monitored = self.monitored.unwrap_or(!person);
        let statement = match kind {
            Artists | Authors => format!(
                "UPDATE {table} SET monitored=$2,monitored_at=CASE WHEN $2 THEN now() END WHERE id=$1 RETURNING json_build_object('id',id,'name',name,'monitored',monitored)"
            ),
            Books | Albums => {
                let parent = if kind == Books { "author" } else { "artist" };
                format!(
                    "UPDATE {table} SET requested=$2 WHERE id=$1 RETURNING json_build_object('id',id,'title',title,'requested',requested,'{parent}Id',{parent}_id)"
                )
            }
            Movies | Tvshows => format!(
                "UPDATE {table} SET requested=$2,monitored=$3 WHERE id=$1 RETURNING json_build_object('id',id,'title',title,'year',year,'tmdbId',tmdb_id,'requested',requested,'monitored',monitored)"
            ),
        };
        let mut query = sqlx::query_scalar(&statement).bind(id).bind(if person {
            monitored
        } else {
            requested
        });
        if matches!(kind, Movies | Tvshows) {
            query = query.bind(monitored);
        }
        let reply = query.fetch_one(&mut *conn).await.map_err(db)?;
        if kind == Tvshows {
            sqlx::query("UPDATE episodes SET requested=CASE
                WHEN $2::jsonb IS NOT NULL THEN coalesce(($2->season_number::text) @> to_jsonb(episode_number),false)
                WHEN $3::integer[] IS NOT NULL THEN season_number=ANY($3)
                ELSE $4 AND season_number>0 END WHERE tv_show_id=$1")
                .bind(id).bind(self.selected_episodes.as_ref().map(|v|json!(v))).bind(&self.selected_seasons).bind(requested)
                .execute(&mut *conn).await.map_err(db)?;
            sqlx::query("UPDATE seasons s SET requested=EXISTS(SELECT FROM episodes WHERE season_id=s.id AND requested) WHERE tv_show_id=$1").bind(id).execute(conn).await.map_err(db)?;
        } else if kind == Albums && !requested {
            sqlx::query("UPDATE tracks SET requested=false WHERE album_id=$1")
                .bind(id)
                .execute(conn)
                .await
                .map_err(db)?;
        }
        Ok(reply)
    }
}

async fn create(
    Extension(kind): Extension<Kind>,
    State(pool): State<PgPool>,
    Json(mut input): Json<Input>,
) -> Result<(StatusCode, Json<Value>), Error> {
    if input.song.is_some() {
        return Err(bad("Use track search for individual recordings."));
    }
    let source = input.source(kind)?;
    if let Some(key) = &source {
        // Legacy imports may contain several copies of one provider ID. Never
        // change multiple library entries in response to a single request.
        let (table, column) = columns(kind);
        let mut tx = pool.begin().await.map_err(db)?;
        let matches = sqlx::query_scalar::<_, Uuid>(&format!(
            "SELECT id FROM {table} WHERE {column}::text=$1 ORDER BY id LIMIT 2 FOR UPDATE"
        ))
        .bind(key)
        .fetch_all(&mut *tx)
        .await
        .map_err(db)?;
        if let [id] = matches.as_slice()
            && matches!(kind, Books | Albums)
            && input.requested.unwrap_or(true)
        {
            let guard = if kind == Books {
                " AND NOT has_file"
            } else {
                ""
            };
            let row=sqlx::query_scalar::<_,Value>(&format!(
                "UPDATE {table} SET requested=true,updated_at=now() WHERE id=$1 AND NOT requested{guard}
                 RETURNING json_build_object('id',id,'title',title,'requested',true)"
            )).bind(id).fetch_optional(&mut *tx).await.map_err(db)?;
            if let Some(result) = row {
                tx.commit().await.map_err(db)?;
                return Ok((StatusCode::OK, Json(result)));
            }
        }
        if !matches.is_empty() {
            return Err(duplicate());
        }
        tx.commit().await.map_err(db)?;
    }
    let mut addition = input.addition(&pool, kind, source).await?;
    let groups = prepare(&mut addition).await?;
    let mut tx = pool.begin().await.map_err(db)?;
    let id = store::insert(&mut tx, &addition, &groups).await?;
    let reply = input.configure(&mut tx, kind, id).await?;
    tx.commit().await.map_err(db)?;
    Ok((StatusCode::CREATED, Json(reply)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Removal {
    confirm: bool,
}

async fn remove(
    Extension(kind): Extension<Kind>,
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    Json(body): Json<Removal>,
) -> Result<Json<Value>, Error> {
    if !body.confirm {
        return Err(bad("Confirm removal first."));
    }
    let table = columns(kind).0;
    let (fk, eligible, related): (&str, &str, &[&str]) = match kind {
        Movies => (
            "movie_id",
            "requested IS FALSE AND has_file IS FALSE",
            &[
                "movie_files",
                "downloads",
                "history",
                "media_versions",
                "blacklisted_releases",
            ],
        ),
        Tvshows => (
            "tv_show_id",
            "requested IS FALSE",
            &[
                "seasons",
                "episodes",
                "episode_files",
                "downloads",
                "history",
                "media_versions",
            ],
        ),
        Artists => ("artist_id", "NOT monitored", &["albums", "history"]),
        Authors => ("author_id", "NOT monitored", &["books"]),
        Albums => (
            "album_id",
            "NOT requested",
            &[
                "tracks",
                "track_files",
                "releases",
                "downloads",
                "history",
                "blacklisted_releases",
            ],
        ),
        Books => (
            "book_id",
            "requested IS FALSE AND has_file IS FALSE",
            &["book_files", "downloads", "history", "blacklisted_releases"],
        ),
    };
    let mut tx = pool.begin().await.map_err(db)?;
    // Lock first, then check all dependents in a fresh snapshot. This also
    // protects against concurrent inserts into the FK-linked child tables.
    sqlx::query(&format!("SELECT FROM {table} WHERE id=$1 FOR UPDATE"))
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?
        .ok_or_else(|| problem(StatusCode::NOT_FOUND, "Catalog entry not found."))?;
    let mut sql = format!(
        "DELETE FROM {table} WHERE id=$1 AND {eligible} AND NOT EXISTS(SELECT FROM media_tags WHERE media_id=$1)"
    );
    for child in related {
        sql.push_str(&format!(
            " AND NOT EXISTS(SELECT FROM {child} WHERE {fk}=$1)"
        ));
    }
    if sqlx::query(&sql)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(db)?
        .rows_affected()
        != 1
    {
        return Err(problem(
            StatusCode::CONFLICT,
            "Only empty, unrequested entries without tags, activity or related records can be removed. Unfollow creators first.",
        ));
    }
    tx.commit().await.map_err(db)?;
    Ok(Json(json!({"id":id,"removed":true})))
}

#[cfg(test)]
mod tests;
