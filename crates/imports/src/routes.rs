//! Non-destructive scan endpoints. A scan discovers work; only an explicit
//! queue action or the separately enabled automatic worker imports a download.
use super::*;
use axum::{
    body::Body,
    extract::Path as Param,
    response::{IntoResponse, Response},
};
use std::convert::Infallible;
use tokio_stream::wrappers::ReceiverStream;

// Short summaries only. A scan never writes guessed matches to the catalog.
static SUMMARIES: LazyLock<Mutex<HashMap<Uuid, Value>>> = LazyLock::new(Mutex::default);

pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/rootfolders/{id}/scan", post(scan_one))
        .route("/rootfolders/{id}/scan-status", get(status))
        .route("/rootfolders/scan-all", post(scan_roots))
        .route("/files/browse-completed", get(browse))
        .route("/files/scan-completed", post(refresh))
        .route("/queue/scan-completed", post(refresh))
        .route("/files/scan-folders", post(folders))
        .route("/files/scan-all", post(all))
        .route("/files/scan-all-stream", post(stream))
        .route("/queue/{id}/import", post(import))
        .route("/queue/{id}/retry", post(import))
        .route("/queue/{id}/files", get(contents))
        .route("/queue/{id}/dismiss", post(dismiss))
}

#[derive(Deserialize, Default)]
struct Choice {
    /// Relative to the download root, as listed by `/queue/{id}/files`.
    path: Option<String>,
}

async fn import(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Param(id): Param<Uuid>,
    body: axum::body::Bytes,
) -> Reply {
    let media = access(&user)?;
    let downloads = root("HAMSTER_DOWNLOAD_ROOT")?;
    let choice = if body.is_empty() {
        Choice::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|_| fail(StatusCode::BAD_REQUEST, "Choose a file of this download."))?
    };
    let choice = choice.path.map(|path| downloads.join(path));
    // Finish the copy if the browser disconnects.
    let outcome = tokio::spawn(async move {
        let result = automatic::attempt(&pool, &downloads, &media, id, choice.as_deref()).await;
        if let Ok(automatic::Outcome::Waiting(why)) = &result {
            automatic::explain(&pool, id, why).await;
        }
        result
    })
    .await
    .map_err(internal)??;
    if let automatic::Outcome::Waiting(why) = outcome {
        return Err((
            StatusCode::CONFLICT,
            Json(json!({"error":why.message,"code":why.code})),
        ));
    }
    Ok(Json(
        json!({"success":true,"filesImported":1,"errors":[],"message":"Imported into your library."}),
    ))
}

/// The files of one waiting download, for choosing by hand.
async fn contents(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Param(id): Param<Uuid>,
) -> Reply {
    if !user.is_admin {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "Administrator access required.",
        ));
    }
    let base = root("HAMSTER_DOWNLOAD_ROOT")?;
    let row = automatic::ready(&mut *pool.acquire().await.map_err(db)?, id).await?;
    let Some((row, kind)) = row.and_then(|row| row.kind().map(|kind| (row, kind))) else {
        return Err(fail(
            StatusCode::CONFLICT,
            "This download cannot be imported file by file right now.",
        ));
    };
    let output = PathBuf::from(row.output_path.trim_end_matches('/'));
    if !output.starts_with(&base) || output == base {
        return Err(fail(
            StatusCode::CONFLICT,
            "The files are outside the download folder.",
        ));
    }
    let folder = output.clone();
    let task = tokio::task::spawn_blocking(move || release::files(&folder, kind));
    let files = tokio::time::timeout(Duration::from_secs(8), task)
        .await
        .map_err(|_| fail(StatusCode::GATEWAY_TIMEOUT, "Storage did not respond."))?
        .map_err(internal)?
        .map_err(file_error)?;
    let main = release::main_file(&files, &output, &row.title);
    let mut list: Vec<_> = files
        .iter()
        .filter_map(|file| {
            let inner = file.path.strip_prefix(&output).ok()?.to_str()?;
            Some(json!({
                "path":file.path.strip_prefix(&base).ok()?.to_str()?,
                "name":if inner.is_empty(){file.path.file_name()?.to_str()?}else{inner},
                "size":file.bytes,
                "suggested":main.contains(&file),
            }))
        })
        .collect();
    list.sort_by_key(|f| std::cmp::Reverse(f["size"].as_u64()));
    list.truncate(200);
    Ok(Json(json!({"files":list})))
}

/// Take a download off the waiting list. Files stay where they are.
async fn dismiss(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Param(id): Param<Uuid>,
) -> Reply {
    access(&user)?;
    let changed = sqlx::query(
        "WITH gone AS (UPDATE downloads SET status='failed',error_message='Not imported. Removed from the queue by an administrator.',updated_at=now(),
            nzb_info=(CASE WHEN jsonb_typeof(nzb_info)='object' THEN nzb_info ELSE '{}'::jsonb END)-'import'||'{\"archivedFailure\":true}'::jsonb
            WHERE id=$1 AND status='importing' RETURNING *)
         INSERT INTO history(event_type,source_title,download_id,movie_id,tv_show_id,episode_id,album_id,book_id,data,created_at)
         SELECT 'import_failed',title,id,movie_id,tv_show_id,episode_id,album_id,book_id,jsonb_build_object('error',error_message),now() FROM gone",
    )
    .bind(id)
    .execute(&pool)
    .await
    .map_err(db)?;
    if changed.rows_affected() == 0 {
        return Err(fail(
            StatusCode::CONFLICT,
            "This download is no longer waiting for import.",
        ));
    }
    Ok(Json(
        json!({"message":"Removed from the queue. Its files were kept."}),
    ))
}

async fn status(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Param(id): Param<Uuid>,
) -> Reply {
    if !user.is_admin {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "Administrator access required.",
        ));
    }
    let mut row=sqlx::query_scalar::<_,Value>("SELECT json_build_object('rootFolderId',id,'status',coalesce(scan_status,'idle'),'lastScannedAt',last_scanned_at,'isScanning',coalesce(scan_status='scanning',false)) FROM root_folders WHERE id=$1")
        .bind(id).fetch_optional(&pool).await.map_err(db)?.ok_or_else(||fail(StatusCode::NOT_FOUND,"Unknown root folder."))?;
    row["summary"] = SUMMARIES
        .lock()
        .unwrap()
        .get(&id)
        .cloned()
        .unwrap_or(Value::Null);
    Ok(Json(row))
}

async fn scan_one(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
    Param(id): Param<Uuid>,
) -> Result<(StatusCode, Json<Value>), Error> {
    start(pool, user, Some(id)).await
}
async fn scan_roots(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
) -> Result<(StatusCode, Json<Value>), Error> {
    start(pool, user, None).await
}

async fn start(
    pool: PgPool,
    user: User,
    id: Option<Uuid>,
) -> Result<(StatusCode, Json<Value>), Error> {
    static RUN: Semaphore = Semaphore::const_new(1);
    let base = access(&user)?;
    let permit = RUN
        .try_acquire()
        .map_err(|_| fail(StatusCode::CONFLICT, "A folder scan is already running."))?;
    let mut rows=sqlx::query_as::<_,(Uuid,String,Option<String>)>("SELECT id,path,media_type FROM root_folders WHERE ($1::uuid IS NULL OR id=$1) ORDER BY id LIMIT 101")
        .bind(id).fetch_all(&pool).await.map_err(db)?;
    rows.retain(|(_, path, _)| Path::new(path).starts_with(&base));
    if rows.is_empty() {
        return Err(fail(
            StatusCode::NOT_FOUND,
            "No folders inside the media root.",
        ));
    }
    if rows.len() > 100 {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "Scan folders individually for libraries with more than 100 roots.",
        ));
    }
    let response = json!({"message":"Folder scan started.","rootFolderId":id,"mediaType":id.and_then(|_|rows[0].2.clone()),"count":rows.len()});
    let ids: Vec<_> = rows.iter().map(|r| r.0).collect();
    sqlx::query("UPDATE root_folders SET scan_status='scanning' WHERE id=ANY($1)")
        .bind(&ids)
        .execute(&pool)
        .await
        .map_err(db)?;
    {
        let mut map = SUMMARIES.lock().unwrap();
        if map.len() + ids.len() > 256 {
            map.clear()
        }
        for key in ids {
            map.remove(&key);
        }
    }
    tokio::spawn(async move {
        let _permit = permit;
        for (root_id, _, media) in rows {
            let mut ok = true;
            let mut totals = json!({});
            for kind in Kind::ALL {
                if media.as_deref().is_some_and(|m| m != kind.spec().media) {
                    continue;
                }
                let result = scan::candidates(
                    State(pool.clone()),
                    Extension(user.clone()),
                    Query(scan::Scan {
                        kind,
                        root_id,
                        after: None,
                    }),
                )
                .await;
                let Ok(Json(report)) = result else {
                    ok = false;
                    break;
                };
                // Books and audiobooks share a library folder.
                let total = &mut totals[kind.spec().media];
                let sum = |key: &str, n: Option<u64>| {
                    json!(total[key].as_u64().unwrap_or_default() + n.unwrap_or_default())
                };
                *total = json!({
                    "unregistered":sum("unregistered",report["files"].as_array().map(|v| v.len() as u64)),
                    "registered":sum("registered",report["registered"].as_u64()),
                    "skipped":sum("skipped",report["skipped"].as_u64()),
                    "truncated":total["truncated"]==true||report["truncated"]==true,
                });
            }
            SUMMARIES.lock().unwrap().insert(root_id, totals);
            if let Err(e) = sqlx::query(
                "UPDATE root_folders SET scan_status=$2,last_scanned_at=now() WHERE id=$1",
            )
            .bind(root_id)
            .bind(if ok { "completed" } else { "failed" })
            .execute(&pool)
            .await
            {
                let _ = db(e);
            }
        }
    });
    Ok((StatusCode::ACCEPTED, Json(response)))
}

async fn pending(pool: &PgPool, base: &Path) -> Result<Vec<Value>, Error> {
    let mut rows=sqlx::query_scalar::<_,Value>("SELECT json_build_object('id',d.id,'title',d.title,'status',d.status,'progress',d.progress,'outputPath',d.output_path,'mediaType',CASE WHEN EXISTS(SELECT FROM books b WHERE b.id=d.book_id AND b.kind='audiobook') THEN 'audiobooks' ELSE d.media_type END,'movieId',d.movie_id,'episodeId',d.episode_id,'bookId',d.book_id,'albumId',d.album_id,'tvShowId',d.tv_show_id,'completedAt',d.completed_at,'startedAt',d.started_at,'downloadClient',c.name) FROM downloads d LEFT JOIN download_clients c ON c.id=d.download_client_id WHERE d.status='importing' AND d.progress=100 AND d.output_path IS NOT NULL ORDER BY d.completed_at DESC LIMIT 200").fetch_all(pool).await.map_err(db)?;
    rows.retain(|r| {
        r["outputPath"].as_str().is_some_and(|s| {
            Path::new(s).starts_with(base) && !s.split('/').any(|p| p.starts_with('.'))
        })
    });
    for row in &mut rows {
        if let Some(path) = row["outputPath"]
            .as_str()
            .and_then(|path| Path::new(path).strip_prefix(base).ok())
        {
            row["relativePath"] = json!(path);
        }
    }
    Ok(rows)
}

async fn browse(State(pool): State<PgPool>, Extension(user): Extension<User>) -> Reply {
    if !user.is_admin {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "Administrator access required.",
        ));
    }
    let base = root("HAMSTER_DOWNLOAD_ROOT")?;
    let importing = pending(&pool, &base).await?;
    let mut report = inventory(&pool, base).await?;
    report["importing"] = json!(importing);
    Ok(Json(report))
}

async fn inventory(pool: &PgPool, base: PathBuf) -> Result<Value, Error> {
    static SLOT: Semaphore = Semaphore::const_new(2);
    let permit = SLOT
        .try_acquire()
        .map_err(|_| fail(StatusCode::TOO_MANY_REQUESTS, "Download scan busy."))?;
    let dir = base.clone();
    let task = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let extensions = [Kind::Movie, Kind::Book, Kind::Audiobook, Kind::Track]
            .map(|kind| kind.spec().extensions)
            .join(" ");
        scan::walk_formats(&dir, &extensions)
    });
    let scan = tokio::time::timeout(Duration::from_secs(8), task)
        .await
        .map_err(|_| fail(StatusCode::GATEWAY_TIMEOUT, "Storage did not respond."))?
        .map_err(internal)?
        .map_err(file_error)?;
    let paths: Vec<_> = scan
        .paths
        .iter()
        .map(|p| base.join(p).to_string_lossy().to_string())
        .collect();
    let untracked=sqlx::query_scalar::<_,String>("SELECT p FROM unnest($1::text[]) p WHERE NOT EXISTS (SELECT FROM downloads d WHERE d.output_path IS NOT NULL AND (p=d.output_path OR starts_with(p,d.output_path||'/'))) ORDER BY p LIMIT 201")
       .bind(paths).fetch_all(pool).await.map_err(db)?;
    let truncated = scan.truncated() || untracked.len() > 200;
    let entries:Vec<_>=untracked.iter().take(200).filter_map(|s|{
        let p=Path::new(s);
        let path=p.strip_prefix(&base).ok()?;
        if path.iter().any(|name|matches!(name.to_string_lossy().to_lowercase().as_str(),"incomplete"|"partial"|"temp"|"tmp")||name.to_string_lossy().starts_with("_UNPACK_")){return None}
        let spoken=p.extension()?.eq_ignore_ascii_case("m4b")||hamster_titles::is_audiobook(path.to_str()?);
        let kind=if Kind::Book.accepts(p){"book"}else if spoken&&Kind::Audiobook.accepts(p){"audiobook"}else if Kind::Track.accepts(p){"track"}else{"movie"};
        let name=p.file_name()?.to_str()?;
        Some(json!({"name":name,"path":s,"relativePath":path,"title":p.file_stem()?.to_str()?,"kind":kind,"mediaType":match kind{"book"|"audiobook"=>"books","track"=>"music",_=>"movies"}}))
    }).collect();
    Ok(
        json!({"processed":scan.paths.len(),"entries":entries,"truncated":truncated,"skipped":scan.skipped(),"imported":0,"created":0,"errors":[],"success":true,"message":"Download folder checked. Review files before importing."}),
    )
}

async fn refresh(State(pool): State<PgPool>, Extension(user): Extension<User>) -> Reply {
    access(&user)?;
    let base = root("HAMSTER_DOWNLOAD_ROOT")?;
    let scanned:i64=sqlx::query_scalar("SELECT count(*) FROM downloads WHERE status IN ('queued','paused','downloading') AND external_id IS NOT NULL").fetch_one(&pool).await.map_err(db)?;
    hamster_jobs::refresh_now(&pool)
        .await
        .map_err(|code| fail(code, "Could not refresh all download clients."))?;
    let ready = pending(&pool, &base).await?;
    Ok(Json(
        json!({"message":"Tracked downloads refreshed.","success":true,"scanned":scanned,"processed":scanned,"ready":ready.len(),"imported":0,"errors":[]}),
    ))
}
async fn folders(State(pool): State<PgPool>, Extension(user): Extension<User>) -> Reply {
    access(&user)?;
    Ok(Json(
        inventory(&pool, root("HAMSTER_DOWNLOAD_ROOT")?).await?,
    ))
}
async fn all(State(pool): State<PgPool>, Extension(user): Extension<User>) -> Reply {
    let Json(api) = refresh(State(pool.clone()), Extension(user.clone())).await?;
    let Json(folder) = folders(State(pool), Extension(user)).await?;
    Ok(Json(
        json!({"success":true,"message":"Checked tracked downloads and files.","apiScan":api,"folderScan":folder,"totalImported":0}),
    ))
}
async fn stream(
    State(pool): State<PgPool>,
    Extension(user): Extension<User>,
) -> Result<Response, Error> {
    access(&user)?;
    let (sender, receiver) = tokio::sync::mpsc::channel::<Result<String, Infallible>>(4);
    tokio::spawn(async move {
        let send = |phase: &str, action: &str, msg: &str| {
            sender.try_send(Ok(format!(
                "{}\n",
                json!({"phase":phase,"action":action,"message":msg})
            )))
        };
        let _ = send("api", "start", "Checking tracked downloads…");
        let result = async {
            let _ = refresh(State(pool.clone()), Extension(user.clone())).await?;
            let _ = send("folder", "start", "Reading the downloads folder…");
            folders(State(pool), Extension(user)).await
        }
        .await;
        match result {
            Ok(Json(folder)) => {
                let _=send("done","complete",&json!({"apiImported":0,"folderImported":0,"totalImported":0,"processed":folder["processed"]}).to_string());
            }
            Err((_, Json(e))) => {
                let _ = send(
                    "done",
                    "error",
                    e["error"].as_str().unwrap_or("Scan failed."),
                );
            }
        }
    });
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, "application/x-ndjson"),
            (
                axum::http::HeaderName::from_static("x-accel-buffering"),
                "no",
            ),
        ],
        Body::from_stream(ReceiverStream::new(receiver)),
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};
    #[tokio::test]
    #[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
    async fn inventory_omits_active_completed_hidden_and_symlinks() {
        let pool = PgPool::connect(&std::env::var("TEST_DATABASE_URL").unwrap())
            .await
            .unwrap();
        let db: String = sqlx::query_scalar("SELECT current_database()")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(db, "hamster_smoke");
        let folder = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(Uuid::new_v4().to_string());
        fs::create_dir_all(folder.join("incomplete")).unwrap();
        for path in [
            "one.pdf",
            "two.mkv",
            "three.mp4",
            ".four.flac",
            "incomplete/five.mp3",
            "six.mp4",
        ] {
            fs::write(folder.join(path), "fixture").unwrap();
        }
        symlink(folder.join("six.mp4"), folder.join("alias.mp4")).unwrap();
        for (file, status) in [
            ("one.pdf", "completed"),
            ("two.mkv", "importing"),
            ("three.mp4", "downloading"),
        ] {
            sqlx::query("INSERT INTO downloads(title,status,progress,output_path,created_at) VALUES ('Fixture',$1,100,$2,now())").bind(status).bind(folder.join(file).to_str()).execute(&pool).await.unwrap();
        }
        let rows = pending(&pool, &folder).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["outputPath"], json!(folder.join("two.mkv")));
        let result = inventory(&pool, folder.clone()).await.unwrap();
        assert_eq!(result["entries"].as_array().unwrap().len(), 1);
        assert_eq!(result["entries"][0]["relativePath"], "six.mp4");
        sqlx::query("DELETE FROM downloads WHERE starts_with(output_path,$1)")
            .bind(folder.to_str())
            .execute(&pool)
            .await
            .unwrap();
        fs::remove_dir_all(folder).unwrap();
    }
}
