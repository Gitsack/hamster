//! Review a whole series or a single season. Never accept paths or episode IDs
//! from the caller. A keep-files preview cannot authorize disk deletion.
use super::*;
use axum::extract::Path as Param;

pub(super) fn router() -> Router<PgPool> {
    Router::new()
        .route("/tvshows/{id}/removal/preview", post(preview))
        .route("/tvshows/{id}/removal/confirm", post(confirm))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Review {
    season_number: Option<i32>,
    delete_files: bool,
}

struct SeriesPlan {
    user: Uuid,
    when: Instant,
    show: Uuid,
    season: Option<i32>,
    scope: series::Scope,
    media: Option<PathBuf>,
    stamps: Vec<files::Stamp>,
}

static REVIEWS: LazyLock<Mutex<HashMap<Uuid, SeriesPlan>>> = LazyLock::new(Mutex::default);

fn media_root(user: &User, disk: bool) -> Result<Option<PathBuf>, Error> {
    links::authorize(user, true)?;
    disk.then(|| access(user)).transpose()
}

async fn preview(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Param(show): Param<Uuid>,
    Json(body): Json<Review>,
) -> Reply {
    let media = media_root(&user, body.delete_files)?;
    prepare_series(&pool, user.id, media, show, body.season_number).await
}

async fn confirm(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Param(show): Param<Uuid>,
    Json(body): Json<Confirmation>,
) -> Reply {
    let disk = match body.confirm.as_str() {
        "keep" => false,
        "delete" => true,
        _ => {
            return Err(fail(
                StatusCode::BAD_REQUEST,
                "Confirm whether to keep or delete the files.",
            ));
        }
    };
    let media = media_root(&user, disk)?;
    tokio::spawn(async move { execute_series(&pool, user.id, media, show, body.token).await })
        .await
        .map_err(internal)?
}

pub(super) async fn prepare_series(
    pool: &PgPool,
    user: Uuid,
    media: Option<PathBuf>,
    show: Uuid,
    season: Option<i32>,
) -> Reply {
    if hamster_storage::moving::busy("tv_shows", show) {
        return Err(fail(StatusCode::CONFLICT, hamster_storage::moving::BUSY));
    }
    let mut tx = pool.begin().await.map_err(db)?;
    let scope = series::load(&mut tx, show, season, media.is_some()).await?;
    tx.commit().await.map_err(db)?;

    let plan = tokio::task::spawn_blocking(move || {
        let stamps = match &media {
            Some(root) => scope
                .records
                .iter()
                .map(|record| inspect(root, record, "tvshows"))
                .collect::<Result<Vec<_>, _>>()?,
            None => Vec::new(),
        };
        Ok::<_, Error>(SeriesPlan {
            user,
            when: Instant::now(),
            show,
            season,
            scope,
            media,
            stamps,
        })
    })
    .await
    .map_err(internal)??;
    let token = Uuid::new_v4();
    let files: Vec<_> = plan
        .scope
        .records
        .iter()
        .map(|f| json!({"id":f.id,"path":f.path,"bytes":f.bytes}))
        .collect();
    let response = json!({"token":token, "title":plan.scope.title,
        "episodeCount":plan.scope.episodes.len(), "seasonNumber":season,
        "files":files, "deleteFiles":plan.media.is_some()});
    let mut reviews = REVIEWS.lock().unwrap();
    reviews.retain(|_, plan| plan.when.elapsed() < TTL);
    if reviews.len() >= 128 {
        return Err(fail(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many pending removal previews. Try again in a few minutes.",
        ));
    }
    reviews.insert(token, plan);
    Ok(Json(response))
}

pub(super) async fn execute_series(
    pool: &PgPool,
    user: Uuid,
    media: Option<PathBuf>,
    show: Uuid,
    token: Uuid,
) -> Reply {
    if hamster_storage::moving::busy("tv_shows", show) {
        return Err(fail(StatusCode::CONFLICT, hamster_storage::moving::BUSY));
    }
    let plan = {
        let mut reviews = REVIEWS.lock().unwrap();
        if !reviews.get(&token).is_some_and(|p| {
            p.user == user && p.show == show && p.when.elapsed() < TTL && p.media == media
        }) {
            return Err(changed());
        }
        reviews.remove(&token).ok_or_else(changed)?
    };
    let mut tx = pool.begin().await.map_err(db)?;
    let disk = media.is_some();
    if series::load(&mut tx, show, plan.season, disk).await? != plan.scope {
        return Err(changed());
    }
    series::apply(&mut tx, show, plan.season, disk).await?;
    if let Some(media) = media {
        finish(tx, media, plan.scope.records, plan.stamps, "tvshows".into()).await
    } else {
        tx.commit().await.map_err(db)?;
        Ok(Json(json!({"deleted":0})))
    }
}
