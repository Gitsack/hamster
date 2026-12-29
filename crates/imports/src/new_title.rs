//! Link a library file whose title is not in the catalog yet. The title and its file
//! are saved together, so a cancelled or failed link leaves nothing behind and
//! automation never sees a title that waits for its file.
use super::*;
use hamster_discovery::{Metadata, OwnedTitle};

pub(super) fn router() -> Router<PgPool> {
    Router::new()
        .route("/imports/new-title/preview", post(preview))
        .route("/imports/new-title/confirm", post(confirm))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    kind: Kind,
    source: String,
    root_id: Uuid,
    #[serde(flatten)]
    title: Metadata,
}

struct Draft {
    user: Uuid,
    kind: Kind,
    title: OwnedTitle,
    root: String,
    source: PathBuf,
    stamp: files::Stamp,
    created: Instant,
}
static DRAFTS: LazyLock<Mutex<HashMap<Uuid, Draft>>> = LazyLock::new(Mutex::default);

fn taken((status, body): Error) -> Error {
    if status != StatusCode::CONFLICT {
        return (status, body);
    }
    fail(
        status,
        "This title is already in your library. Choose it from your library entries instead.",
    )
}

/// Insert the title and return the entry its file belongs to.
async fn insert(
    conn: &mut PgConnection,
    draft: &mut Draft,
    track: Option<(i32, i32)>,
) -> Result<(Uuid, Target), Error> {
    let title = draft.title.insert(conn).await.map_err(taken)?;
    let item = if draft.kind == Kind::Track {
        let (disc, number) = track.ok_or_else(|| {
            fail(
                StatusCode::BAD_REQUEST,
                "Choose the track this file belongs to.",
            )
        })?;
        sqlx::query_scalar(
            "SELECT id FROM tracks WHERE album_id=$1 AND disc_number=$2 AND track_number=$3 ORDER BY id LIMIT 1",
        )
        .bind(title)
        .bind(disc)
        .bind(number)
        .fetch_one(&mut *conn)
        .await
        .map_err(db)?
    } else {
        title
    };
    let target = find(conn, draft.kind, "", Some(item), true)
        .await?
        .pop()
        .filter(|target| target.2 == draft.root)
        .ok_or_else(stale)?;
    Ok((title, target))
}

async fn preview(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(input): Json<Request>,
) -> Reply {
    let media = access(&user)?;
    if !matches!(input.kind, Kind::Movie | Kind::Book | Kind::Track) {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "New titles can be added here for movies, books and albums.",
        ));
    }
    let source = PathBuf::from(input.source);
    if !input.kind.accepts(&source) {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "Choose a supported file for this media type.",
        ));
    }
    let name = source.to_str().ok_or_else(stale)?.to_owned();
    let spec = input.kind.spec();
    let mut conn = pool.acquire().await.map_err(db)?;
    let root = sqlx::query_scalar::<_, String>(
        "SELECT path FROM root_folders WHERE id=$1 AND (media_type=$2 OR media_type IS NULL)",
    )
    .bind(input.root_id)
    .bind(spec.media)
    .fetch_optional(&mut *conn)
    .await
    .map_err(db)?
    .filter(|path| Path::new(path).starts_with(&media))
    .ok_or_else(|| {
        fail(
            StatusCode::NOT_FOUND,
            "Choose a registered folder for this media type.",
        )
    })?;
    online(&mut conn, &root).await?;
    unregistered(&mut conn, &root, &name).await?;
    // The provider lookup below must not hold a database connection.
    drop(conn);
    let (dest, path) = (PathBuf::from(&root), source.clone());
    let stamp = tokio::task::spawn_blocking(move || files::existing(&media, &dest, &path))
        .await
        .map_err(internal)?
        .map_err(file_error)?;
    let title = OwnedTitle::prepare(&pool, spec.media, input.title, input.root_id, user.id).await?;
    let mut draft = Draft {
        user: user.id,
        kind: input.kind,
        title,
        root,
        source,
        stamp,
        created: Instant::now(),
    };
    let tracks: Vec<_> = draft
        .title
        .tracks()
        .map(|(disc, number, title)| json!({"disc":disc,"number":number,"title":title}))
        .collect();
    let first = draft.title.tracks().next().map(|(d, n, _)| (d, n));
    // Rehearse the insert and roll it back, so a duplicate or another folder of the
    // same artist or author shows up before anything is confirmed.
    let mut tx = pool.begin().await.map_err(db)?;
    let (_, target) = insert(&mut tx, &mut draft, first).await?;
    tx.rollback().await.map_err(db)?;
    let label = if input.kind == Kind::Track {
        Value::Null
    } else {
        json!(target.1)
    };
    let token = Uuid::new_v4();
    let response = json!({
        "token":token,"title":label,"destination":Path::new(&draft.root).join(&draft.source),
        "bytes":draft.stamp.bytes,"tracks":tracks
    });
    let mut drafts = DRAFTS.lock().unwrap();
    drafts.retain(|_, draft| draft.created.elapsed() < Duration::from_secs(300));
    if drafts.len() >= 64 {
        return Err(fail(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many pending imports. Try again in five minutes.",
        ));
    }
    drafts.insert(token, draft);
    Ok(Json(response))
}

#[derive(Deserialize)]
struct Confirmation {
    token: Uuid,
    disc: Option<i32>,
    number: Option<i32>,
}
async fn confirm(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Json(input): Json<Confirmation>,
) -> Reply {
    let media = access(&user)?;
    let permit = COPY
        .try_acquire()
        .map_err(|_| fail(StatusCode::TOO_MANY_REQUESTS, "Another import is running."))?;
    let draft = DRAFTS
        .lock()
        .unwrap()
        .remove(&input.token)
        .filter(|d| d.user == user.id && d.created.elapsed() < Duration::from_secs(300))
        .ok_or_else(stale)?;
    let track = input.disc.zip(input.number);
    if draft.kind == Kind::Track
        && !draft
            .title
            .tracks()
            .any(|(disc, number, _)| track == Some((disc, number)))
    {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "Choose the track this file belongs to.",
        ));
    }
    // Finish the transaction if the browser disconnects.
    tokio::spawn(async move {
        let _permit = permit;
        link(&pool, draft, track, media).await
    })
    .await
    .map_err(internal)?
}

/// Title and file in one transaction. Every error rolls both back.
async fn link(pool: &PgPool, mut draft: Draft, track: Option<(i32, i32)>, media: PathBuf) -> Reply {
    online(&mut *pool.acquire().await.map_err(db)?, &draft.root).await?;
    let mut tx = pool.begin().await.map_err(db)?;
    let (id, target) = insert(&mut tx, &mut draft, track).await?;
    let title = target.1.clone();
    let plan = Plan {
        user: draft.user,
        kind: draft.kind,
        target,
        source: draft.source,
        link_in_place: true,
        part: None,
        stamp: draft.stamp,
        created: draft.created,
    };
    let Json(saved) = save(pool, tx, None, plan, media, None).await?;
    Ok(Json(
        json!({"id":id,"title":title,"fileId":saved["fileId"]}),
    ))
}
