//! All server folder requests start at the configured media root. Never follow symlinks.
use super::{Error, Reply, bad, db};
use axum::{
    Extension, Json, Router,
    extract::{Query, State},
    http::StatusCode,
    routing::get,
};
use hamster_auth::User;
use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, openat, statat};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::{
    fs::File,
    path::{Component, Path, PathBuf},
    time::Duration,
};
use tokio::sync::Semaphore;

pub(super) fn router() -> Router<PgPool> {
    Router::new()
        .route("/filesystem/browse", get(browse))
        .route("/filesystem/check", get(check))
        .route("/filesystem/quick-paths", get(quick))
}

fn base() -> Result<PathBuf, Error> {
    std::env::var("HAMSTER_MEDIA_ROOT")
        .ok()
        .map(PathBuf::from)
        .filter(|root| {
            root.is_absolute()
                && root.parent().is_some()
                && !root.components().any(|c| matches!(c, Component::ParentDir))
        })
        .ok_or_else(|| bad("Configure HAMSTER_MEDIA_ROOT to point to a media folder."))
}

fn scope(user: &User) -> Result<PathBuf, Error> {
    if !user.is_admin {
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({"error":"Administrator access required."})),
        ));
    }
    base()
}

fn visible(name: &str) -> bool {
    !name.starts_with('.') && !name.chars().any(|c| c.is_control() || c == '\\')
}
fn resolve(root: &Path, input: &str) -> Result<PathBuf, Error> {
    let invalid = || bad("Choose an existing folder inside the media root.");
    let mut path = root.to_owned();
    for component in Path::new(input)
        .strip_prefix(root)
        .map_err(|_| invalid())?
        .components()
    {
        let Component::Normal(name) = component else {
            return Err(invalid());
        };
        if !name.to_str().is_some_and(visible) {
            return Err(invalid());
        }
        path.push(name);
    }
    Ok(path)
}

fn open(path: &Path) -> std::io::Result<File> {
    let mut dir = File::open("/")?;
    for part in path
        .strip_prefix("/")
        .map_err(|_| std::io::ErrorKind::InvalidInput)?
        .components()
    {
        let Component::Normal(name) = part else {
            return Err(std::io::ErrorKind::InvalidInput.into());
        };
        dir = openat(
            &dir,
            name,
            OFlags::RDONLY
                | OFlags::DIRECTORY
                | OFlags::NOFOLLOW
                | OFlags::NONBLOCK
                | OFlags::CLOEXEC,
            Mode::empty(),
        )?
        .into();
    }
    Ok(dir)
}

async fn bounded<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    static LIMIT: Semaphore = Semaphore::const_new(4);
    let permit = LIMIT.try_acquire().map_err(|_| {
        (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({"error":"Folder browser busy."})),
        )
    })?;
    // Keep the permit in a stalled NAS call even after the response times out.
    let task = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work()
    });
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .map_err(|_| {
            (
                StatusCode::GATEWAY_TIMEOUT,
                Json(json!({"error":"Storage did not respond."})),
            )
        })?
        .map_err(|_| bad("Unable to read folder."))?
}

pub(super) async fn directory(input: &str) -> Result<String, Error> {
    let path = resolve(&base()?, input)?;
    bounded(move || {
        open(&path).map_err(|_| bad("Choose an accessible folder without symlinks."))?;
        path.into_os_string()
            .into_string()
            .map_err(|_| bad("Invalid folder name."))
    })
    .await
}

#[derive(Deserialize)]
struct Input {
    #[serde(default)]
    path: String,
}

async fn browse(Extension(user): Extension<User>, Query(q): Query<Input>) -> Reply {
    let root = scope(&user)?;
    let path = if q.path.is_empty() {
        root.clone()
    } else {
        resolve(&root, &q.path)?
    };
    bounded(move || listing(&root, &path)).await
}

fn listing(root: &Path, path: &Path) -> Reply {
    let denied = || bad("Cannot browse this folder. Check the path and permissions.");
    let dir = open(path).map_err(|_| denied())?;
    let mut rows = Vec::new();
    let mut truncated = false;
    for (i, item) in Dir::read_from(&dir).map_err(|_| denied())?.enumerate() {
        if i >= 4096 || rows.len() >= 500 {
            truncated = true;
            break;
        }
        let item = item.map_err(|_| denied())?;
        let Ok(name) = item.file_name().to_str() else {
            continue;
        };
        if !visible(name) {
            continue;
        }
        if statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW)
            .is_ok_and(|s| FileType::from_raw_mode(s.st_mode) == FileType::Directory)
        {
            rows.push(name.to_string())
        }
    }
    rows.sort_by_cached_key(|s| s.to_lowercase());
    let directories: Vec<_> = rows
        .into_iter()
        .map(|name| entry(&name, &path.join(&name)))
        .collect();
    let parent = path.parent().filter(|p| p.starts_with(root));
    Ok(Json(
        json!({"path":path,"parent":parent,"directories":directories,"truncated":truncated}),
    ))
}

fn entry(name: &str, path: &Path) -> Value {
    json!({"name":name,"path":path,"isDirectory":true})
}

async fn check(Extension(user): Extension<User>, Query(q): Query<Input>) -> Reply {
    let root = scope(&user)?;
    let path = resolve(&root, &q.path)?;
    bounded(move || {
        let dir = open(&path).is_ok();
        let file = !dir
            && path != root
            && path
                .parent()
                .and_then(|parent| open(parent).ok())
                .is_some_and(|parent| {
                    path.file_name().is_some_and(|name| {
                        statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW).is_ok_and(|s| {
                            FileType::from_raw_mode(s.st_mode) == FileType::RegularFile
                        })
                    })
                });
        Ok(Json(
            json!({"path":path,"exists":dir||file,"isDirectory":dir}),
        ))
    })
    .await
}

async fn quick(State(pool): State<PgPool>, Extension(user): Extension<User>) -> Reply {
    let root = scope(&user)?;
    let rows = sqlx::query_as::<_, (String, String)>(
        "SELECT name,path FROM root_folders ORDER BY name,id LIMIT 100",
    )
    .fetch_all(&pool)
    .await
    .map_err(db)?;
    bounded(move || shortcuts(&root, rows)).await
}

fn shortcuts(root: &Path, rows: Vec<(String, String)>) -> Reply {
    open(root).map_err(|_| bad("The media root is unavailable."))?;
    let mut paths = vec![entry("Media root", root)];
    for (name, input) in rows {
        if let Ok(path) = resolve(root, &input)
            && path != root
            && open(&path).is_ok()
        {
            paths.push(entry(&name, &path));
        }
    }
    Ok(Json(json!({"paths":paths})))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};
    #[test]
    fn confines_folders_and_filters_shortcuts() {
        let base = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(uuid::Uuid::new_v4().to_string());
        let root = base.join("media");
        let child = root.join("Movies");
        fs::create_dir_all(&child).unwrap();
        fs::create_dir(root.join(".private")).unwrap();
        fs::write(root.join("file"), "test").unwrap();
        symlink(&base, root.join("outside")).unwrap();
        symlink(&child, root.join("inside")).unwrap();
        let data = listing(&root, &root).unwrap().0;
        assert!(data["parent"].is_null());
        assert_eq!(data["directories"], json!([entry("Movies", &child)]));
        assert_eq!(listing(&root, &child).unwrap().0["parent"], json!(root));
        for rejected in ["outside/media", "inside", "file"] {
            assert!(open(&root.join(rejected)).is_err())
        }
        for rejected in ["../media", ".private", "../../"] {
            assert!(resolve(&root, root.join(rejected).to_str().unwrap()).is_err())
        }
        assert!(resolve(&root, base.join("media2").to_str().unwrap()).is_err());
        let paths = shortcuts(
            &root,
            vec![
                ("A".into(), child.display().to_string()),
                ("B".into(), base.display().to_string()),
                ("C".into(), root.join("outside").display().to_string()),
            ],
        )
        .unwrap()
        .0;
        assert_eq!(paths["paths"].as_array().unwrap().len(), 2);
        fs::remove_dir_all(base).unwrap()
    }
    #[tokio::test]
    async fn rejects_non_admin() {
        let user = User {
            id: uuid::Uuid::new_v4(),
            email: String::new(),
            full_name: None,
            is_admin: false,
        };
        let response = browse(
            Extension(user),
            Query(Input {
                path: String::new(),
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(response.0, StatusCode::FORBIDDEN);
    }
}
