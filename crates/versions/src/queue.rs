use super::*;

pub(super) async fn episodes(State(pool): State<PgPool>, Path(show): Path<Uuid>) -> Reply {
    let rows=sqlx::query_scalar::<_,Value>("SELECT jsonb_build_object('id',e.id,'seasonNumber',season_number,
        'episodeNumber',episode_number,'title',title) FROM episodes e WHERE tv_show_id=$1
        AND EXISTS(SELECT 1 FROM episode_files f WHERE f.episode_id=e.id AND f.tv_show_id=e.tv_show_id)
        ORDER BY season_number,episode_number")
        .bind(show).fetch_all(&pool).await.map_err(db)?;
    let versions=sqlx::query_scalar::<_,Value>("SELECT jsonb_build_object('id',v.id,'profileId',v.profile_id,'label',v.label,
        'status',v.status,'path',v.relative_path,'size',v.size_bytes,'error',v.error,'encoder',v.encoder,'completedAt',v.completed_at,
        'episode',jsonb_build_object('id',e.id,'seasonNumber',e.season_number,'episodeNumber',e.episode_number,'title',e.title),
        'downloadUrl',CASE WHEN v.status='ready' THEN '/api/v1/versions/'||v.id||'/download' END,
        'retry',v.status='failed' OR (v.status IN ('encoding','queued') AND v.encoder IN ('libx264','rust-queue') AND v.heartbeat_at < now()-interval '10 minutes'))
        FROM media_versions v JOIN episodes e ON e.id=v.episode_id WHERE v.tv_show_id=$1 ORDER BY e.season_number,e.episode_number,v.created_at")
        .bind(show).fetch_all(&pool).await.map_err(db)?;
    let profiles = load(&pool, false)
        .await?
        .into_iter()
        .filter(|v| v["forTv"] == true)
        .collect::<Vec<_>>();
    Ok(Json(
        json!({"profiles":profiles,"episodesWithFiles":rows.len(),"episodes":rows,"versions":versions}),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct TvRequest {
    profile_id: Uuid,
    episode_id: Option<Uuid>,
    season_number: Option<i32>,
    limit: Option<i64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Batch {
    limit: i64,
}

pub(super) async fn tv(
    State(pool): State<PgPool>,
    Path(show): Path<Uuid>,
    Json(request): Json<TvRequest>,
) -> Reply {
    if request.episode_id.is_some() && request.season_number.is_some() {
        return Err(bad("Choose an episode or a season"));
    }
    let limit = if request.episode_id.is_some() {
        1
    } else {
        request.limit.ok_or_else(|| bad("Specify a batch size"))?
    };
    launch(
        pool,
        request.profile_id,
        Scope::Tv(show, request.episode_id, request.season_number),
        limit,
    )
    .await
}
pub(super) async fn backfill(
    State(pool): State<PgPool>,
    Path(profile): Path<Uuid>,
    Json(batch): Json<Batch>,
) -> Reply {
    launch(pool, profile, Scope::Movies, batch.limit).await
}
#[derive(Clone, Copy)]
pub(super) enum Scope {
    Movie(Uuid),
    Movies,
    Tv(Uuid, Option<Uuid>, Option<i32>),
}

pub(super) async fn launch(pool: PgPool, profile_id: Uuid, scope: Scope, limit: i64) -> Reply {
    if !(1..=10).contains(&limit) {
        return Err(bad("Choose 1–10 copies per batch."));
    }
    let slot = ENCODER.try_acquire().map_err(|_| {
        error(
            StatusCode::TOO_MANY_REQUESTS,
            "Another batch is being encoded.",
        )
    })?;
    let tv = matches!(scope, Scope::Tv(..));
    let single = matches!(scope, Scope::Movie(_) | Scope::Tv(_, Some(_), _));
    let item = load(&pool, !tv)
        .await?
        .into_iter()
        .find(|row| row["id"] == json!(profile_id) && (!tv || row["forTv"] == true))
        .ok_or_else(missing)?;
    let profile: Profile = serde_json::from_value(item).map_err(|_| bad("Invalid profile"))?;
    profile.validate()?;
    // Only the explicit scope can create jobs. Never drain unrelated queued
    // work or inherit any existing request to remove an original.
    let mut tx = pool.begin().await.map_err(db)?;
    let ids:Vec<Uuid>=match scope {
        Scope::Tv(show,episode,season)=>sqlx::query_scalar(
            "SELECT e.id FROM episodes e WHERE e.tv_show_id=$1 AND ($2::uuid IS NULL OR e.id=$2)
            AND ($3::int IS NULL OR e.season_number=$3)
            AND EXISTS(SELECT 1 FROM episode_files f WHERE f.episode_id=e.id AND f.tv_show_id=e.tv_show_id AND f.version_label IS NULL)
            AND ($2 IS NOT NULL OR NOT EXISTS(SELECT 1 FROM media_versions v WHERE v.episode_id=e.id AND v.label=$4))
            ORDER BY e.season_number,e.episode_number,e.id LIMIT $5")
            .bind(show).bind(episode).bind(season).bind(&profile.label).bind(limit).fetch_all(&mut *tx).await.map_err(db)?,
        Scope::Movies|Scope::Movie(_)=>sqlx::query_scalar(
            "SELECT m.id FROM movies m WHERE (m.id=$1 OR ($1::uuid IS NULL AND m.kind='movie'))
            AND EXISTS(SELECT 1 FROM movie_files f WHERE f.movie_id=m.id AND f.version_label IS NULL)
            AND ($1 IS NOT NULL OR NOT EXISTS(SELECT 1 FROM media_versions v WHERE v.movie_id=m.id AND v.label=$2))
            ORDER BY m.sort_title,m.id LIMIT $3")
            .bind(if let Scope::Movie(id)=scope{Some(id)}else{None}).bind(&profile.label).bind(limit)
            .fetch_all(&mut *tx).await.map_err(db)?
    };
    let conflict = if tv { "episode_id" } else { "movie_id" };
    let sql=format!("INSERT INTO media_versions(movie_id,episode_id,tv_show_id,profile_id,label,status,encoder,heartbeat_at,created_at)
        VALUES($1,$2,$3,$4,$5,'queued','rust-queue',now(),now()) ON CONFLICT({conflict},label) DO UPDATE SET
        profile_id=$4,status='queued',encoder='rust-queue',heartbeat_at=now(),updated_at=now(),error=null
        WHERE $6 AND media_versions.relative_path IS NULL AND NOT media_versions.keep_only AND media_versions.staged_source_path IS NULL
          AND (media_versions.status='failed' OR (media_versions.status IN ('queued','encoding') AND media_versions.encoder IN ('libx264','rust-queue')
             AND media_versions.heartbeat_at < now()-interval '10 minutes'))
        RETURNING id");
    let mut jobs = Vec::new();
    for owner in ids {
        let id = sqlx::query_scalar::<_, Uuid>(&sql)
            .bind((!tv).then_some(owner))
            .bind(tv.then_some(owner))
            .bind(if let Scope::Tv(show, ..) = scope {
                Some(show)
            } else {
                None
            })
            .bind(profile_id)
            .bind(&profile.label)
            .bind(single)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db)?;
        if let Some(id) = id {
            jobs.push(id)
        }
    }
    tx.commit().await.map_err(db)?;
    if jobs.is_empty() && single {
        return Err(error(
            StatusCode::CONFLICT,
            "Already exists, in progress or missing an original.",
        ));
    }
    let response = if single {
        json!({"id":jobs[0],"queued":true,"status":"queued"})
    } else {
        json!({"queued":jobs.len()})
    };
    tokio::spawn(async move {
        let _slot = slot;
        for &id in &jobs {
            let claimed=sqlx::query("UPDATE media_versions SET status='encoding',encoder='libx264',heartbeat_at=now(),updated_at=now()
                WHERE id=$1 AND status='queued' AND encoder='rust-queue' AND NOT keep_only AND profile_id=$2 AND staged_source_path IS NULL")
                .bind(id).bind(profile_id).execute(&pool).await;
            if !matches!(claimed,Ok(r) if r.rows_affected()==1) {
                continue;
            }
            // Resolve the current original immediately before encoding, not
            // when the batch was requested hours earlier.
            let sql = if tv {
                "SELECT r.path,f.relative_path FROM media_versions v JOIN tv_shows t ON t.id=v.tv_show_id
                JOIN root_folders r ON r.id=t.root_folder_id JOIN episode_files f ON f.episode_id=v.episode_id AND f.tv_show_id=t.id
                WHERE v.id=$1 AND f.version_label IS NULL ORDER BY coalesce(f.date_added,f.created_at) DESC,f.id LIMIT 1"
            } else {
                "SELECT r.path,f.relative_path FROM media_versions v JOIN movies m ON m.id=v.movie_id
                JOIN root_folders r ON r.id=m.root_folder_id JOIN movie_files f ON f.movie_id=m.id
                WHERE v.id=$1 AND f.version_label IS NULL ORDER BY coalesce(f.date_added,f.created_at) DESC,f.id LIMIT 1"
            };
            match sqlx::query_as::<_, (String, String)>(sql)
                .bind(id)
                .fetch_one(&pool)
                .await
            {
                Ok((root, path)) => process(&pool, id, root, path, profile.clone(), &jobs).await,
                Err(_) => {
                    let _=sqlx::query("UPDATE media_versions SET status='failed',error='Original unavailable',updated_at=now() WHERE id=$1 AND status='encoding'").bind(id).execute(&pool).await;
                }
            }
        }
    });
    Ok(Json(response))
}
