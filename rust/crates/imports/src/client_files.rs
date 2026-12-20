use super::*;
use axum::{
    extract::Path as Param,
    http::{HeaderMap, Method},
    response::Response,
};
use rustix::fs::{AtFlags, Dir, FileType, statat};

pub(super) fn router() -> Router<PgPool> {
    Router::new()
        .route("/downloadclients/{id}/browse", get(browse))
        .route("/downloadclients/{id}/download", get(download))
        .route("/downloadclients/{id}/import", post(plan))
}

#[derive(Deserialize, Default)]
struct Location {
    #[serde(default)]
    path: String,
}
fn invalid() -> Error {
    fail(
        StatusCode::BAD_REQUEST,
        "Select a file within the client download folder.",
    )
}
fn supported(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default();
    [Kind::Movie, Kind::Book, Kind::Track].iter().any(|k| {
        k.spec()
            .extensions
            .split_whitespace()
            .any(|v| v.eq_ignore_ascii_case(ext))
    })
}
async fn locate(
    pool: &PgPool,
    id: Uuid,
    input: &str,
) -> Result<(PathBuf, PathBuf, PathBuf), Error> {
    let downloads = root("HAMSTER_DOWNLOAD_ROOT")?;
    let settings: Value = sqlx::query_scalar("SELECT settings FROM download_clients WHERE id=$1")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(db)?
        .ok_or_else(stale)?;
    let settings = if let Some(s) = settings.as_str() {
        serde_json::from_str(s).map_err(|_| invalid())?
    } else {
        settings
    };
    let base = settings["localPath"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| downloads.clone());
    let target = base.join(input);
    let relative = target.strip_prefix(&downloads).map_err(|_| invalid())?;
    if !base.starts_with(&downloads)
        || !target.starts_with(&base)
        || relative
            .iter()
            .any(|n| n.to_string_lossy().starts_with('.'))
    {
        return Err(invalid());
    }
    Ok((downloads, base, target))
}
async fn browse(
    State(pool): State<PgPool>,
    Param(id): Param<Uuid>,
    Query(q): Query<Location>,
) -> Reply {
    let (_, base, target) = locate(&pool, id, &q.path).await?;
    tokio::task::spawn_blocking(move||{
 let fd=files::directory(&target).map_err(file_error)?;
 let mut items=Vec::new();
 let mut truncated=false;
 for (i,entry) in Dir::read_from(&fd).map_err(|_|invalid())?.enumerate(){
 if i>=4000||items.len()>=500{truncated=true;break}
 let Ok(e)=entry else{continue};
 let Ok(name)=e.file_name().to_str() else{continue};
 if name.starts_with('.')||name.chars().any(char::is_control){continue}
 let Ok(stat)=statat(&fd,name,AtFlags::SYMLINK_NOFOLLOW)else{continue};
 let kind=FileType::from_raw_mode(stat.st_mode);
 let path=target.join(name);
 if kind==FileType::Directory||(kind==FileType::RegularFile&&supported(&path)){
 items.push(json!({"name":name,"path":path,"isDirectory":kind==FileType::Directory,"size":stat.st_size}))
 }
 }
 items.sort_by(|a,b|b["isDirectory"].as_bool().cmp(&a["isDirectory"].as_bool()).then_with(||a["name"].as_str().cmp(&b["name"].as_str())));
 Ok(Json(json!({"basePath":base,"path":target,"parentPath":if target==base{None}else{target.parent()},"canGoUp":target!=base,"items":items,"truncated":truncated})))
 }).await.map_err(internal)?
}
async fn download(
    State(pool): State<PgPool>,
    Param(id): Param<Uuid>,
    Query(q): Query<Location>,
    method: Method,
    headers: HeaderMap,
) -> Result<Response, Error> {
    let (root, _, path) = locate(&pool, id, &q.path).await?;
    if !supported(&path) {
        return Err(invalid());
    }
    let relative = path.strip_prefix(&root).map_err(|_| invalid())?;
    let file = hamster_playback::file::open(
        files::local(&root).display().to_string(),
        relative.display().to_string(),
    )
    .await
    .map_err(|_| stale())?;
    file.serve(headers, method == Method::HEAD, true)
        .await
        .map_err(|s| fail(s, "Unable to serve file"))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Import {
    path: String,
    kind: Kind,
    target_id: Uuid,
}
async fn plan(
    state: State<PgPool>,
    user: Extension<User>,
    Param(id): Param<Uuid>,
    Json(data): Json<Import>,
) -> Reply {
    let (_, _, path) = locate(&state.0, id, &data.path).await?;
    preview(
        state,
        user,
        Json(Selection {
            source: path.display().to_string(),
            kind: data.kind,
            target_id: data.target_id,
            root_id: None,
            link_in_place: false,
        }),
    )
    .await
}
