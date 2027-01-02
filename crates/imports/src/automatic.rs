//! Opt-in import of finished downloads. No inference from global search results.
use super::*;
use hamster_titles::Identity;
use sqlx::Connection;

// The queue looks both up in pg_locks. See jobs/src/classified.sql and server/src/dashboard.sql.
const LOCK: i64 = 0x48616d496d707274;
pub(super) const MANUAL: i64 = LOCK + 1;

pub async fn run(pool: PgPool) {
    for key in ["HAMSTER_JOBS", "HAMSTER_WRITABLE", "HAMSTER_AUTO_IMPORT"] {
        if !matches!(std::env::var(key).as_deref(), Ok("1" | "true")) {
            return;
        }
    }
    let (Ok(downloads), Ok(media)) = (root("HAMSTER_DOWNLOAD_ROOT"), root("HAMSTER_MEDIA_ROOT"))
    else {
        tracing::warn!("Automatic import disabled: configure the media and download roots");
        return;
    };
    let mut cursor = Uuid::nil();
    loop {
        let ids=sqlx::query_scalar::<_,Uuid>("SELECT id FROM downloads WHERE status='importing' AND id>$1 AND completed_at IS NOT NULL AND output_path IS NOT NULL ORDER BY id LIMIT 25")
            .bind(cursor).fetch_all(&pool).await;
        match ids {
            Ok(rows) => {
                for id in &rows {
                    cursor = *id;
                    match attempt(&pool, &downloads, &media, *id, None).await {
                        Ok(Outcome::Imported) => tracing::info!(%id,"Completed import"),
                        Ok(Outcome::Waiting(why)) => explain(&pool, *id, &why).await,
                        Err((StatusCode::SERVICE_UNAVAILABLE, Json(problem))) => {
                            tracing::warn!(%id,reason=%problem["error"],"Import postponed")
                        }
                        Err((_, Json(problem))) => {
                            let text = problem["error"].as_str().unwrap_or("The import failed.");
                            tracing::warn!(%id,reason=%text,"Import requires manual review");
                            explain(&pool, *id, &Waiting::new("failed", text)).await
                        }
                    }
                }
                if rows.len() < 25 {
                    cursor = Uuid::nil()
                }
            }
            Err(error) => {
                let _ = db(error);
            }
        }
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}

fn normalized(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

fn matches_name(
    path: &Path,
    kind: Kind,
    title: &str,
    detail: &str,
    identity: Option<&Identity>,
) -> bool {
    let Some(stem) = path.file_stem().and_then(|v| v.to_str()) else {
        return false;
    };
    if !kind.accepts(path) {
        return false;
    }
    let title = normalized(title);
    let name = normalized(stem);
    if title.is_empty()
        || name
            .split_whitespace()
            .any(|x| matches!(x, "sample" | "trailer" | "partial" | "incomplete"))
    {
        return false;
    }
    // These release names follow their own scheme and name the item exactly.
    let file = path.file_name().and_then(|v| v.to_str());
    if identity.is_some_and(|item| file.is_some_and(|name| item.matches(name))) {
        return true;
    }
    match kind {
        Kind::Movie => name == format!("{title} {detail}").trim_end(),
        Kind::Episode => name == format!("{title} {detail}"),
        Kind::Book | Kind::Audiobook => {
            name == title || name == format!("{} {title}", normalized(detail))
        }
        Kind::Track => false,
    }
}

/// Why a finished download is not in the library yet. The code picks the next step in the UI.
#[derive(Debug, PartialEq)]
pub(super) struct Waiting {
    pub code: &'static str,
    pub message: String,
}
impl Waiting {
    pub(super) fn new(code: &'static str, message: &str) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}
#[derive(Debug, PartialEq)]
pub(super) enum Outcome {
    Imported,
    Waiting(Waiting),
}
fn wait(code: &'static str, message: &str) -> Result<Outcome, Error> {
    Ok(Outcome::Waiting(Waiting::new(code, message)))
}
fn settling() -> Result<Outcome, Error> {
    wait(
        "settling",
        "The download just finished. It can be imported in a minute.",
    )
}

fn busy() -> Result<Outcome, Error> {
    wait(
        "busy",
        "Another import is running. This one can start when it is done.",
    )
}

/// Keep the reason with the download so the queue can show it.
pub(super) async fn explain(pool: &PgPool, id: Uuid, why: &Waiting) {
    if why.code == "busy" {
        return;
    }
    let result = sqlx::query(
        "UPDATE downloads SET nzb_info=(CASE WHEN jsonb_typeof(nzb_info)='object' THEN nzb_info ELSE '{}'::jsonb END)||jsonb_build_object('import',$2::jsonb)
         WHERE id=$1 AND status='importing' AND nzb_info->'import' IS DISTINCT FROM $2::jsonb",
    )
    .bind(id)
    .bind(json!({"code":why.code,"message":why.message}))
    .execute(pool)
    .await;
    if let Err(error) = result {
        let _ = db(error);
    }
}

#[derive(PartialEq)]
pub(super) struct Ready {
    pub output_path: String,
    pub media: String,
    pub target: Uuid,
    pub title: String,
    pub detail: String,
    pub release: String,
}
impl Ready {
    pub(super) fn kind(&self) -> Option<Kind> {
        match self.media.as_str() {
            "movies" => Some(Kind::Movie),
            "books" => Some(Kind::Book),
            "audiobooks" => Some(Kind::Audiobook),
            "tv" => Some(Kind::Episode),
            _ => None,
        }
    }
    pub(super) fn wanted(&self, kind: Kind) -> release::Wanted<'_> {
        release::Wanted {
            kind,
            title: &self.title,
            detail: &self.detail,
        }
    }
}
pub(super) async fn ready(conn: &mut PgConnection, id: Uuid) -> Result<Option<Ready>, Error> {
    // A series or album reference alone cannot identify an episode or track.
    let row = sqlx::query_as::<_, (String, String, Uuid, String, String, String)>(include_str!(
        "ready.sql"
    ))
    .bind(id)
    .fetch_optional(conn)
    .await
    .map_err(db)?;
    Ok(row.map(
        |(output_path, media, target, title, release, detail)| Ready {
            output_path,
            media,
            target,
            title,
            detail,
            release,
        },
    ))
}

/// Name the first rule in ready.sql that this download does not meet.
async fn not_ready(conn: &mut PgConnection, id: Uuid) -> Result<Outcome, Error> {
    let code = sqlx::query_scalar::<_, String>(include_str!("waiting.sql"))
        .bind(id)
        .fetch_optional(conn)
        .await
        .map_err(db)?;
    match code.as_deref() {
        None => wait("gone", "This download is no longer waiting for import."),
        Some("settling") => settling(),
        Some("pack") => wait(
            "pack",
            "This download holds several items. Match its files to the library.",
        ),
        Some("duplicate") => wait(
            "duplicate",
            "Another download for the same title is still in the queue.",
        ),
        Some("missing") => wait(
            "missing",
            "The download client did not report where it saved the files.",
        ),
        Some("unlinked") => wait(
            "unlinked",
            "This download is not linked to a library title. Import its file manually.",
        ),
        _ => wait("busy", "Hamster is already working on this download."),
    }
}

pub(super) async fn attempt(
    pool: &PgPool,
    downloads: &Path,
    media: &Path,
    id: Uuid,
    // A file an administrator picked from this download. It skips the name check only.
    choice: Option<&Path>,
) -> Result<Outcome, Error> {
    let Ok(_permit) = COPY.try_acquire() else {
        return busy();
    };
    let mut conn = pool.acquire().await.map_err(db)?;
    let tx = conn.begin().await.map_err(db)?;
    let outcome = locked(pool, tx, downloads, media, id, choice).await;
    // Dropping a transaction only queues its rollback. Finish it here, or the next import
    // can still find the locks of this one.
    if let Err(error) = conn.ping().await {
        let _ = db(error);
    }
    outcome
}

async fn locked(
    pool: &PgPool,
    mut tx: sqlx::Transaction<'_, sqlx::Postgres>,
    downloads: &Path,
    media: &Path,
    id: Uuid,
    choice: Option<&Path>,
) -> Result<Outcome, Error> {
    let acquired = sqlx::query_scalar::<_, bool>("SELECT pg_try_advisory_xact_lock($1)")
        .bind(LOCK)
        .fetch_one(&mut *tx)
        .await
        .map_err(db)?;
    if !acquired {
        return busy();
    }
    let Some(row) = ready(&mut tx, id).await? else {
        return not_ready(&mut tx, id).await;
    };
    let Some(kind) = row.kind() else {
        return not_ready(&mut tx, id).await;
    };
    let identity = hamster_titles::identity(&mut tx, kind.spec().media, row.target)
        .await
        .map_err(db)?;
    let output = PathBuf::from(row.output_path.trim_end_matches('/'));
    if !output.starts_with(downloads)
        || output == downloads
        || output
            .to_string_lossy()
            .split('/')
            .skip(1)
            .any(|s| s.is_empty() || s.starts_with('.'))
    {
        return wait(
            "missing",
            "The files are outside the folder Hamster imports from. Check the path mapping of the download client.",
        );
    }
    let Some(target) = find(&mut tx, kind, "", Some(row.target), false)
        .await?
        .pop()
    else {
        let exists = sqlx::query_scalar::<_, bool>(&format!(
            "SELECT coalesce(i.has_file,false) OR EXISTS(SELECT FROM {f}_files WHERE {f}_id=i.id) FROM {} i WHERE i.id=$1",
            kind.spec().table,
            f = kind.spec().file
        ))
        .bind(row.target)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?;
        return if exists == Some(true) {
            wait(
                "exists",
                "Your library already has a file for this title. Hamster never replaces it by itself.",
            )
        } else {
            wait(
                "folder",
                "This title has no library folder. Choose one in its settings first.",
            )
        };
    };
    online(&mut tx, &target.2).await?;
    let listed = {
        let output = output.clone();
        tokio::task::spawn_blocking(move || release::files(&output, kind))
            .await
            .map_err(internal)?
    };
    let Ok(listed) = listed else {
        return wait(
            "missing",
            "Hamster could not read the downloaded files. Check that they still exist and that the folder is mounted.",
        );
    };
    let source = if let Some(choice) = choice {
        let Some(file) = listed.into_iter().find(|f| f.path == choice) else {
            return wait("choose", "That file is no longer part of this download.");
        };
        file.path
    } else if let [file] = release::main_file(&listed, &output, &row.title)[..] {
        let exact = matches_name(&file.path, kind, &row.title, &row.detail, identity.as_ref());
        if !exact && !row.wanted(kind).accepts(&row.release, &file.path) {
            return wait(
                "choose",
                "The file name does not clearly match this title. Check it and choose the file.",
            );
        }
        file.path.clone()
    } else if listed.is_empty() {
        return wait(
            "missing",
            "No supported media file is in this download. It may still need unpacking.",
        );
    } else {
        return wait(
            "choose",
            "Several files could be the right one. Choose which to import.",
        );
    };
    // An exact name stays. Anything else gets a clean library name.
    let filename = if matches!(kind, Kind::Movie | Kind::Episode)
        && !matches_name(&source, kind, &row.title, &row.detail, identity.as_ref())
    {
        row.wanted(kind).filename(&source)
    } else {
        None
    };
    let from = downloads.to_owned();
    let base = media.to_owned();
    let staged = tokio::task::spawn_blocking(move || {
        let open = |source: &Path, target: &Target| {
            files::open(
                &from,
                &base,
                source,
                Path::new(&target.2),
                filename.as_deref(),
                target.3.as_ref(),
            )
        };
        let pair = open(&source, &target).map_err(file_error)?;
        if !pair.settled() {
            return Ok(Err(pair.linked()));
        }
        let plan = Plan {
            user: Uuid::nil(),
            kind,
            target,
            source,
            stamp: pair.stamp.clone(),
            link_in_place: false,
            part: None,
            created: Instant::now(),
        };
        let staged = pair.stage().map_err(file_error)?;
        // A client may have replaced the directory entry during the copy.
        let current = open(&plan.source, &plan.target).map_err(file_error)?;
        Ok::<_, Error>(if current.stamp == plan.stamp {
            Ok((staged, plan))
        } else {
            Err(false)
        })
    })
    .await
    .map_err(internal)??;
    let (copy, plan) = match staged {
        Ok(staged) => staged,
        Err(false) => return settling(),
        Err(true) => {
            return wait(
                "linked",
                "This file has another hard link, so Hamster does not import it by itself. Remove the other link and try again, or enter the path of the file under Import.",
            );
        }
    };
    if ready(&mut tx, id).await? != Some(row) {
        return wait(
            "gone",
            "This download changed during the import. Try again.",
        );
    }
    let _ = save(pool, tx, Some(copy), plan, media.to_owned(), Some(id)).await?;
    Ok(Outcome::Imported)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_filenames_only() {
        let movie =
            |name: &str| matches_name(Path::new(name), Kind::Movie, "Silver River", "2022", None);
        assert!(movie("Silver.River.(2022).mkv"));
        for name in [
            "Silver River 2023.mp4",
            "Silver River 2022 sample.mp4",
            "Silver River 2022.mp3",
            "Other.mkv",
        ] {
            assert!(!movie(name))
        }
        assert!(matches_name(
            Path::new("Skyline.S01E02.mkv"),
            Kind::Episode,
            "Skyline",
            "s01e02",
            None
        ));
        assert!(!matches_name(
            Path::new("Skyline.S01E03.mkv"),
            Kind::Episode,
            "Skyline",
            "s01e02",
            None
        ));
        assert!(matches_name(
            Path::new("Eli Cole - Orchard.pdf"),
            Kind::Book,
            "Orchard",
            "Eli Cole",
            None
        ));
        let batman = Identity::Issue {
            series: hamster_titles::Issue::Number(125),
            title: "Batman".into(),
        };
        let comic = |name: &str| {
            matches_name(
                Path::new(name),
                Kind::Book,
                "Batman #125",
                "Batman",
                Some(&batman),
            )
        };
        assert!(comic("Batman 125 (2022) (Digital).cbz"));
        assert!(!comic("Batman 126 (2022) (Digital).cbz"));
        assert!(!comic("Batman 125 (2022).mp3"));
    }
}

/// Only one import runs at a time, and a running or recent one changes what the queue reports.
/// So these tests take turns.
#[cfg(test)]
pub(super) static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn single_file_worker() {
    use std::{fs, time::SystemTime};
    let _turn = TURN.lock().await;
    let pool = PgPool::connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    let database: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(database, "hamster_smoke");
    let id = Uuid::new_v4();
    let base = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(id.to_string());
    let src = base.join("incoming");
    let dst = base.join("library");
    fs::create_dir_all(&src).unwrap();
    fs::create_dir(&dst).unwrap();
    let path = src.join("River.2022.mkv");
    let original = src.join("temporary");
    fs::write(&original, "original").unwrap();
    fs::File::options()
        .write(true)
        .open(&original)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(120))
        .unwrap();
    sqlx::query("INSERT INTO root_folders(id,name,path,created_at) VALUES ($1,'Test',$2,now())")
        .bind(id)
        .bind(dst.to_str())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO movies(id,title,year,root_folder_id,created_at) VALUES ($1,'River',2022,$1,now())").bind(id).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO downloads(id,movie_id,media_type,title,status,progress,remaining_bytes,output_path,created_at,completed_at) VALUES ($1,$1,'movies','River','downloading',100,0,$2,now(),now()-interval '2 minutes')").bind(id).bind(path.to_str()).execute(&pool).await.unwrap();
    let tick = || async {
        attempt(&pool, &src, &dst, id, None)
            .await
            .map(|o| o == Outcome::Imported)
    };
    std::os::unix::fs::symlink(&original, &path).unwrap();
    assert!(!tick().await.unwrap());
    sqlx::query("UPDATE downloads SET status='importing' WHERE id=$1")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(!tick().await.unwrap());
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(!tick().await.unwrap());
    fs::remove_dir(&path).unwrap();
    fs::rename(&original, &path).unwrap();
    // A registered file in an empty folder means the share is not mounted.
    let other: Uuid = sqlx::query_scalar("INSERT INTO movies(title,root_folder_id,has_file,created_at) VALUES ('Lake',$1,true,now()) RETURNING id").bind(id).fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) VALUES ($1,'Lake.mkv',4,now())").bind(other).execute(&pool).await.unwrap();
    assert_eq!(tick().await.unwrap_err().0, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(fs::read_dir(&dst).unwrap().count(), 0);
    sqlx::query("DELETE FROM movies WHERE id=$1")
        .bind(other)
        .execute(&pool)
        .await
        .unwrap();
    let duplicate:Uuid=sqlx::query_scalar("INSERT INTO downloads(movie_id,title,status,created_at) VALUES ($1,'Other','queued',now()) RETURNING id").bind(id).fetch_one(&pool).await.unwrap();
    assert!(!tick().await.unwrap());
    sqlx::query("DELETE FROM downloads WHERE id=$1")
        .bind(duplicate)
        .execute(&pool)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(LOCK)
        .execute(&mut *tx)
        .await
        .unwrap();
    assert!(!tick().await.unwrap());
    tx.rollback().await.unwrap();
    sqlx::query("UPDATE downloads SET nzb_info=$2 WHERE id=$1")
        .bind(id)
        .bind(json!({"manualImportOnly":true}))
        .execute(&pool)
        .await
        .unwrap();
    assert!(!tick().await.unwrap());
    sqlx::query("UPDATE downloads SET nzb_info=NULL WHERE id=$1")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(tick().await.unwrap());
    assert!(!tick().await.unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), "original");
    assert_eq!(
        fs::read_to_string(dst.join("River.2022.mkv")).unwrap(),
        "original"
    );
    let status: String = sqlx::query_scalar("SELECT status FROM downloads WHERE id=$1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "completed");
    super::cleanup::exercise(&pool, id, &src, &dst, "River.2022.mkv").await;
    // A normalized SAB filename must not become a loose video in the TV root.
    let episode = src.join("North Sea S01E02.mkv");
    fs::write(&episode, "original").unwrap();
    fs::File::open(&episode)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(120))
        .unwrap();
    for sql in [
        "INSERT INTO tv_shows(id,title,year,root_folder_id,created_at) VALUES ($1,'North Sea',2026,$1,now())",
        "INSERT INTO seasons(id,tv_show_id,season_number,created_at) VALUES ($1,$1,1,now())",
        "INSERT INTO episodes(id,tv_show_id,season_id,season_number,episode_number,created_at) VALUES ($1,$1,$1,1,2,now())",
    ] {
        sqlx::query(sql).bind(id).execute(&pool).await.unwrap();
    }
    let download: Uuid = sqlx::query_scalar("INSERT INTO downloads(episode_id,tv_show_id,media_type,title,status,progress,remaining_bytes,output_path,created_at,completed_at) VALUES ($1,$1,'tv','North Sea','importing',100,0,$2,now(),now()-interval '2 minutes') RETURNING id")
        .bind(id).bind(episode.to_str()).fetch_one(&pool).await.unwrap();
    assert_eq!(
        attempt(&pool, &src, &dst, download, None).await.unwrap(),
        Outcome::Imported
    );
    let relative: String =
        sqlx::query_scalar("SELECT relative_path FROM episode_files WHERE episode_id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(relative, "North Sea (2026)/Season 01/North Sea S01E02.mkv");
    assert_eq!(fs::read(dst.join(&relative)).unwrap(), b"original");
    super::cleanup::exercise(&pool, download, &src, &dst, &relative).await;
    assert!(!dst.join("North Sea S01E02.mkv").exists());
    sqlx::query("DELETE FROM downloads WHERE id=$1")
        .bind(download)
        .execute(&pool)
        .await
        .unwrap();
    for table in ["downloads", "movies", "tv_shows", "root_folders"] {
        sqlx::query(&format!("DELETE FROM {table} WHERE id=$1"))
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
    }
    fs::remove_dir_all(base).unwrap();
}

#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn client_folders() {
    use std::{fs, time::SystemTime};
    let _turn = TURN.lock().await;
    let pool = PgPool::connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    let database: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(database, "hamster_smoke");
    let id = Uuid::new_v4();
    let base = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(id.to_string());
    let (src, dst) = (base.join("incoming"), base.join("library"));
    fs::create_dir_all(&dst).unwrap();
    let write = |path: &str, bytes: usize| {
        let path = src.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![1; bytes]).unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(120))
            .unwrap();
    };
    sqlx::query("INSERT INTO root_folders(id,name,path,created_at) VALUES ($1,'Test',$2,now())")
        .bind(id)
        .bind(dst.to_str())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO tv_shows(id,title,year,root_folder_id,created_at) VALUES ($1,'Skyline',2015,$1,now())").bind(id).execute(&pool).await.unwrap();
    let season: Uuid = sqlx::query_scalar(
        "INSERT INTO seasons(tv_show_id,season_number,created_at) VALUES ($1,2,now()) RETURNING id",
    )
    .bind(id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let mut jobs = vec![];
    for number in 3..=5 {
        let release = format!("Skyline.S02E0{number}.1080p.WEB-GRP");
        let episode: Uuid = sqlx::query_scalar("INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,created_at) VALUES ($1,$2,2,$3,'Tide',now()) RETURNING id").bind(id).bind(season).bind(number).fetch_one(&pool).await.unwrap();
        let job: Uuid = sqlx::query_scalar("INSERT INTO downloads(episode_id,tv_show_id,media_type,title,status,progress,remaining_bytes,output_path,created_at,completed_at) VALUES ($1,$2,'tv',$3,'importing',100,0,$4,now(),now()-interval '2 minutes') RETURNING id")
            .bind(episode).bind(id).bind(&release).bind(src.join(&release).to_str()).fetch_one(&pool).await.unwrap();
        jobs.push(job);
    }
    // A nested folder with a promo clip, a sample and a meaningless file name.
    write("Skyline.S02E03.1080p.WEB-GRP/inner/a81f.mkv", 4000);
    write("Skyline.S02E03.1080p.WEB-GRP/inner/RARBG.mp4", 10);
    write("Skyline.S02E03.1080p.WEB-GRP/sample-a81f.mkv", 3000);
    // Two candidates, and a file that names another episode.
    write("Skyline.S02E04.1080p.WEB-GRP/one.mkv", 4000);
    write("Skyline.S02E04.1080p.WEB-GRP/two.mkv", 3900);
    write("Skyline.S02E05.1080p.WEB-GRP/Skyline.S02E06.mkv", 4000);
    let run = async |job: Uuid, choice: Option<PathBuf>| {
        attempt(&pool, &src, &dst, job, choice.as_deref())
            .await
            .unwrap()
    };
    let code = |outcome: &Outcome| match outcome {
        Outcome::Waiting(why) => why.code,
        Outcome::Imported => "imported",
    };
    assert_eq!(run(jobs[0], None).await, Outcome::Imported);
    let season = dst.join("Skyline (2015)/Season 02");
    assert_eq!(
        fs::read(season.join("Skyline S02E03.mkv")).unwrap().len(),
        4000
    );
    let (status, path): (String, String) =
        sqlx::query_as("SELECT status,output_path FROM downloads WHERE id=$1")
            .bind(jobs[0])
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(status, "completed");
    assert!(path.ends_with("inner/a81f.mkv"), "{path}");
    assert!(Path::new(&path).exists(), "the download stays");

    let rivals = run(jobs[1], None).await;
    assert_eq!(code(&rivals), "choose");
    let Outcome::Waiting(why) = rivals else {
        unreachable!()
    };
    explain(&pool, jobs[1], &why).await;
    let saved: Option<String> =
        sqlx::query_scalar("SELECT nzb_info->'import'->>'code' FROM downloads WHERE id=$1")
            .bind(jobs[1])
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(saved.as_deref(), Some("choose"));
    // Only files of this very download can be picked.
    let foreign = src.join("Skyline.S02E05.1080p.WEB-GRP/Skyline.S02E06.mkv");
    assert_eq!(code(&run(jobs[1], Some(foreign.clone())).await), "choose");
    let pick = src.join("Skyline.S02E04.1080p.WEB-GRP/two.mkv");
    assert_eq!(run(jobs[1], Some(pick)).await, Outcome::Imported);
    assert_eq!(
        fs::read(season.join("Skyline S02E04.mkv")).unwrap().len(),
        3900
    );
    let info: Value = sqlx::query_scalar("SELECT nzb_info FROM downloads WHERE id=$1")
        .bind(jobs[1])
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(info.get("import").is_none(), "{info}");

    // A second hard link stays until someone removes it. Waiting a minute would not help.
    let other = base.join("seeding.mkv");
    fs::hard_link(&foreign, &other).unwrap();
    assert_eq!(code(&run(jobs[2], Some(foreign.clone())).await), "linked");
    fs::remove_file(&other).unwrap();
    assert_eq!(code(&run(jobs[2], None).await), "choose");
    sqlx::query(
        "UPDATE episodes SET has_file=true WHERE id=(SELECT episode_id FROM downloads WHERE id=$1)",
    )
    .bind(jobs[2])
    .execute(&pool)
    .await
    .unwrap();
    // Each attempt releases its locks before it returns, so the next one never finds them.
    for _ in 0..50 {
        let outcome = run(jobs[2], Some(foreign.clone())).await;
        assert_eq!(code(&outcome), "exists");
    }
    assert_eq!(code(&run(jobs[0], None).await), "gone");

    sqlx::query("DELETE FROM downloads WHERE id=ANY($1)")
        .bind(&jobs)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM tv_shows WHERE id=$1")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM root_folders WHERE id=$1")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    fs::remove_dir_all(&base).unwrap();
}

/// "Just finished" must not hide a download that nobody gets into the library.
#[tokio::test]
#[ignore = "Requires TEST_DATABASE_URL pointing to an isolated local migrated hamster_smoke database"]
async fn a_settling_download_is_reported_once_it_waits_too_long() {
    use std::fs;
    let _turn = TURN.lock().await;
    let pool = PgPool::connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    let database: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(database, "hamster_smoke");
    let id = Uuid::new_v4();
    let base = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(id.to_string());
    let (src, dst) = (base.join("incoming"), base.join("library"));
    fs::create_dir_all(&src).unwrap();
    fs::create_dir(&dst).unwrap();
    fs::write(src.join("River.2022.mkv"), "original").unwrap();
    let release = format!("River.2022.{id}");
    for sql in [
        "INSERT INTO users(id,email,password,created_at) VALUES ($1,$1::text||'@example.invalid','',now())",
        "INSERT INTO movies(id,title,year,created_at) VALUES ($1,'River',2022,now())",
        "INSERT INTO recommendation_feedback(user_id,media_type,external_id,action,created_at) VALUES ($1,'movie',$1::text,'requested',now())",
    ] {
        sqlx::query(sql).bind(id).execute(&pool).await.unwrap();
    }
    sqlx::query("INSERT INTO root_folders(id,name,path,created_at) VALUES ($1,'Test',$2,now())")
        .bind(id)
        .bind(dst.to_str())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE movies SET root_folder_id=$1 WHERE id=$1")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    // What the queue and the counts say to an administrator and to the member who asked,
    // and whether Needs you has it. `running` is how long an import may take.
    const LIMIT: &str = "interval '3 hours'";
    let stuck = async |movie: Uuid, running: &'static str| {
        let classified = include_str!("../../jobs/src/classified.sql");
        let dashboard = include_str!("../../server/src/dashboard.sql");
        for sql in [classified, dashboard] {
            assert_eq!(sql.matches(LIMIT).count(), 1);
        }
        let classified = format!("{classified} SELECT stuck FROM classified WHERE movie_id=$1");
        let mut found = [false; 3];
        for (found, is_admin) in found.iter_mut().zip([true, false]) {
            let user = User {
                id,
                full_name: None,
                email: String::new(),
                is_admin,
            };
            let sql = hamster_jobs::scoped(&classified, &user, 2).replace(LIMIT, running);
            let mut query = sqlx::query_scalar(&sql).bind(movie);
            if !is_admin {
                query = query.bind(id);
            }
            *found = query.fetch_one(&pool).await.unwrap();
        }
        // The dashboard has titles only, so name just this one.
        let mut tx = pool.begin().await.unwrap();
        sqlx::query("UPDATE downloads SET title='Named here' WHERE movie_id=$1")
            .bind(movie)
            .execute(&mut *tx)
            .await
            .unwrap();
        let data: Value = sqlx::query_scalar(&dashboard.replace(LIMIT, running))
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        tx.rollback().await.unwrap();
        found[2] = data["stuck"].to_string().contains("Named here");
        found
    };
    let reported = async || stuck(id, LIMIT).await;
    let mut late = vec![];
    for offline in [false, true] {
        sqlx::query("INSERT INTO downloads(id,movie_id,media_type,title,status,progress,remaining_bytes,output_path,created_at,updated_at,completed_at) VALUES ($1,$1,'movies',$2,'importing',100,0,$3,now(),now(),now())")
            .bind(id)
            .bind(&release)
            .bind(src.join("River.2022.mkv").to_str())
            .execute(&pool)
            .await
            .unwrap();
        // Asked right away, by the worker or by an administrator.
        let Outcome::Waiting(why) = attempt(&pool, &src, &dst, id, None).await.unwrap() else {
            panic!("imported too early")
        };
        assert_eq!(why.code, "settling");
        explain(&pool, id, &why).await;
        assert_eq!(reported().await, [false; 3], "offline {offline}");
        sqlx::query("UPDATE downloads SET completed_at=now()-interval '11 minutes',updated_at=now()-interval '11 minutes' WHERE id=$1")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        if offline {
            // The worker keeps trying, but an outage is no reason it would save.
            fs::remove_dir(&dst).unwrap();
            let error = attempt(&pool, &src, &dst, id, None).await.unwrap_err();
            assert_eq!(error.0, StatusCode::SERVICE_UNAVAILABLE);
        }
        late.push(reported().await);
        sqlx::query("DELETE FROM downloads WHERE id=$1")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
    }
    // Nobody came back to it, and the library folder went offline.
    assert_eq!(late, [[true; 3]; 2]);

    // A healthy copy takes longer than ten minutes. Neither it nor what waits behind it is stuck.
    let next = Uuid::new_v4();
    sqlx::query("INSERT INTO movies(id,title,year,created_at) VALUES ($1,'Lake',2022,now())")
        .bind(next)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO recommendation_feedback(user_id,media_type,external_id,action,created_at) VALUES ($1,'movie',$2::text,'requested',now())")
        .bind(id).bind(next).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO downloads(id,movie_id,media_type,title,status,nzb_info,created_at,updated_at,completed_at) SELECT m,m,'movies',$3,'importing',info,now(),t,t FROM (VALUES ($1,'{\"import\":{\"code\":\"settling\"}}'::jsonb),($2,NULL)) v(m,info), (SELECT now()-interval '11 minutes' t) w")
        .bind(id).bind(next).bind(&release).execute(&pool).await.unwrap();
    let said = async |running: &'static str| (stuck(id, running).await, stuck(next, running).await);
    let healthy = ([false; 3], [false; 3]);
    let waiting = ([true; 3], [true; 3]);
    assert_eq!(said(LIMIT).await, waiting);
    let mut import = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(LOCK)
        .execute(&mut *import)
        .await
        .unwrap();
    assert_eq!(said(LIMIT).await, healthy, "automatic import");
    // A copy beyond the limit hangs. Here the limit is shorter instead of the copy longer.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(said("interval '1 second'").await, waiting, "hanging import");
    import.rollback().await.unwrap();
    assert_eq!(said(LIMIT).await, waiting);
    let import = announce(&pool).await.unwrap();
    assert_eq!(said(LIMIT).await, healthy, "manual import");
    import.rollback().await.unwrap();
    // The worker pauses before it takes the next one.
    let done = Uuid::new_v4();
    sqlx::query("INSERT INTO downloads(id,title,status,created_at,updated_at) VALUES ($1,'Done','completed',now(),now()-interval '1 minute')")
        .bind(done).execute(&pool).await.unwrap();
    assert_eq!(said(LIMIT).await, healthy, "between two imports");
    // Whatever else is imported, a day is too long.
    sqlx::query("UPDATE downloads SET completed_at=now()-interval '25 hours',updated_at=now()-interval '25 hours' WHERE id=$1")
        .bind(id).execute(&pool).await.unwrap();
    assert_eq!(said(LIMIT).await, ([true; 3], [false; 3]), "a day");
    sqlx::query("DELETE FROM downloads WHERE id=ANY($1)")
        .bind([id, next, done])
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM movies WHERE id=$1")
        .bind(next)
        .execute(&pool)
        .await
        .unwrap();
    for table in ["movies", "root_folders", "users"] {
        sqlx::query(&format!("DELETE FROM {table} WHERE id=$1"))
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
    }
    fs::remove_dir_all(base).unwrap();
}
