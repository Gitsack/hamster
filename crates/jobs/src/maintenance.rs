//! Queue maintenance is limited to reversible actions on explicit records.
use super::*;

pub(super) async fn debug(State(pool): State<PgPool>, Extension(user): Extension<User>) -> Reply {
    admin(user)?;
    // Never serialize provider names, paths, identifiers, settings or remote history.
    let counts:Value=sqlx::query_scalar("SELECT jsonb_build_object(
 'enabledClients',(SELECT count(*) FROM download_clients WHERE enabled),
 'active',count(*) FILTER(WHERE d.status IN ('queued','downloading','paused')),
 'untracked',count(*) FILTER(WHERE d.status IN ('queued','downloading','paused') AND (d.external_id IS NULL OR c.enabled IS NOT TRUE)),
 'awaitingImport',count(*) FILTER(WHERE d.status='importing'),
 'missingOutput',count(*) FILTER(WHERE d.status='importing' AND d.output_path IS NULL))
 FROM downloads d LEFT JOIN download_clients c ON c.id=d.download_client_id").fetch_one(&pool).await.map_err(database)?;
    Ok(Json(json!({"counts":counts,"monitor":monitor_status()})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Archive {
    pub ids: Vec<Uuid>,
    #[serde(default)]
    pub restore: bool,
}
const ARCHIVE: &str = concat!(
    include_str!("classified.sql"),
    "
UPDATE downloads d SET nzb_info=CASE WHEN $3 THEN d.nzb_info-'archivedFailure'
 ELSE coalesce(d.nzb_info,'{}'::jsonb)||'{\"archivedFailure\":true}'::jsonb END
FROM classified c WHERE c.id=d.id AND d.id=ANY($1) AND d.status='failed' AND c.status='failed'
AND (d.nzb_info IS NULL OR jsonb_typeof(d.nzb_info)='object')
AND c.archived=$3 AND ($2='all' OR ($2='attention' AND c.severity='error')
 OR ($2='routine' AND c.severity IN ('warning','info')))"
);
pub(super) async fn archive(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Query(f): Query<Filter>,
    Json(req): Json<Archive>,
) -> Reply {
    admin(user)?;
    let severity = f.severity.as_deref().unwrap_or("all");
    if !(1..=200).contains(&req.ids.len()) || !matches!(severity, "all" | "routine" | "attention") {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "Select up to 200 failures and a valid severity",
        ));
    }
    let count = sqlx::query(ARCHIVE)
        .bind(&req.ids)
        .bind(severity)
        .bind(req.restore)
        .execute(&pool)
        .await
        .map_err(database)?
        .rows_affected();
    Ok(Json(json!({"count":count,"restored":req.restore})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Choice {
    pub pause_id: Option<Uuid>,
    pub keep_id: Option<Uuid>,
}
// Only exact release names for the same target and client. Never infer
// equivalence from similar titles, series names or season numbers.
const DUPLICATES:&str="WITH ranked AS (
 SELECT d.id,d.title,d.progress,
 first_value(d.id) OVER identity_group AS keep_id,first_value(d.progress) OVER identity_group AS keep_progress
 FROM downloads d JOIN download_clients c ON c.id=d.download_client_id
 WHERE c.enabled AND c.type IN ('sabnzbd','nzbget','transmission','qbittorrent','deluge')
 AND d.status IN ('queued','downloading') AND d.external_id IS NOT NULL AND d.title<>''
 AND num_nonnulls(d.movie_id,d.episode_id,d.book_id,d.album_id)=1
 WINDOW identity_group AS (PARTITION BY d.download_client_id,lower(d.title),d.movie_id,d.episode_id,d.tv_show_id,d.album_id,d.book_id,d.nzb_info->>'trackId'
 ORDER BY d.progress DESC NULLS LAST,d.created_at,d.id))
 SELECT jsonb_build_object('pauseId',id,'keepId',keep_id,'title',title,'progress',progress,'keepProgress',keep_progress)
 FROM ranked WHERE id<>keep_id AND ($1::uuid IS NULL OR id=$1) ORDER BY title,id LIMIT 100";
pub(super) async fn deduplicate(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(req): Json<Choice>,
) -> Reply {
    admin(user)?;
    let rows = sqlx::query_scalar::<_, Value>(DUPLICATES)
        .bind(req.pause_id)
        .fetch_all(&pool)
        .await
        .map_err(database)?;
    match (req.pause_id, req.keep_id) {
        (None, None) => Ok(Json(json!({"duplicates":rows,"paused":0,"removed":0}))),
        (Some(pause), Some(keep))
            if rows.first().is_some_and(|row| row["keepId"] == json!(keep)) =>
        {
            monitor::change(&pool, pause, client::Action::Pause).await?;
            Ok(Json(json!({"paused":1,"removed":0})))
        }
        _ => Err(error(
            StatusCode::CONFLICT,
            "Queue changed. Review duplicates again.",
        )),
    }
}
