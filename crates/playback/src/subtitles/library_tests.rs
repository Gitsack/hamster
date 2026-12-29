//! Sidecars, downloads and timing against real tables.
use super::{
    provider::{Account, Answer, Found, Provider, Quota, Refusal, Service, Session, Wanted},
    *,
};

/// Files by ID, and a quota that counts down.
struct Shelf {
    files: HashMap<&'static str, &'static [u8]>,
    left: Mutex<u32>,
}
impl Provider for Shelf {
    fn search<'a>(&'a self, _: &'a Wanted) -> Answer<'a, Vec<Found>> {
        unreachable!()
    }
    fn sign_in<'a>(&'a self, _: &'a str, _: &'a str) -> Answer<'a, Session> {
        unreachable!()
    }
    fn sign_out<'a>(&'a self, _: &'a Account) -> Answer<'a, ()> {
        unreachable!()
    }
    fn download<'a>(&'a self, _: &'a Account, id: &'a str) -> Answer<'a, (Vec<u8>, Option<Quota>)> {
        Box::pin(async move {
            let mut left = self.left.lock().unwrap();
            *left = left.checked_sub(1).ok_or(Refusal::Quota(None))?;
            let quota = Quota {
                remaining: Some(*left),
                ..Quota::default()
            };
            Ok((self.files[id].to_vec(), Some(quota)))
        })
    }
    fn quota<'a>(&'a self, _: &'a Account) -> Answer<'a, Option<Quota>> {
        unreachable!()
    }
}

fn person(id: Uuid, is_admin: bool) -> User {
    User {
        id,
        full_name: None,
        email: "viewer@example.invalid".into(),
        is_admin,
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated Hamster test database"]
async fn adds_plays_times_and_removes_subtitles() {
    let media = tempfile::tempdir().unwrap();
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    // Real constraints matter here, so work in the real tables and roll back by hand.
    let mut ids = Vec::new();
    for _ in 0..2 {
        ids.push(
            sqlx::query_scalar::<_, Uuid>(
                "INSERT INTO users(email,password,created_at) VALUES($1,'x',now()) RETURNING id",
            )
            .bind(format!("{}@example.invalid", Uuid::new_v4()))
            .fetch_one(&pool)
            .await
            .unwrap(),
        );
    }
    let root: Uuid = sqlx::query_scalar(
        "INSERT INTO root_folders(name,path,media_type,created_at) VALUES('Subtitles',$1,'movies',now()) RETURNING id",
    )
    .bind(media.path().to_str().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    let movie: Uuid = sqlx::query_scalar(
        "INSERT INTO movies(title,year,root_folder_id,created_at) VALUES('River',2022,$1,now()) RETURNING id",
    )
    .bind(root)
    .fetch_one(&pool)
    .await
    .unwrap();
    let file: Uuid = sqlx::query_scalar(
        "INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) VALUES($1,'River/River.mkv',4,now()) RETURNING id",
    )
    .bind(movie)
    .fetch_one(&pool)
    .await
    .unwrap();

    let folder = media.path().join("River");
    std::fs::create_dir(&folder).unwrap();
    // Not a video: the probe fails, and the other sources must still work.
    std::fs::write(folder.join("River.mkv"), "fake").unwrap();
    let line = "1\n00:00:01,000 --> 00:00:02,000\nBeside\n";
    std::fs::write(folder.join("River.en.srt"), line).unwrap();
    let secret = media.path().join("secret.srt");
    std::fs::write(&secret, line).unwrap();
    std::os::unix::fs::symlink(&secret, folder.join("River.de.srt")).unwrap();

    let owner = person(ids[0], false);
    let other = person(ids[1], false);
    let list = async |user: &User| tracks(&pool, "movie", file, user, &None).await.unwrap();
    let play_as = async |user: &User, local: Local, track: &str| {
        vtt(
            Extension(user.clone()),
            local,
            State(pool.clone()),
            Path(("movie".into(), file, track.into())),
        )
        .await
    };
    let play = async |track: &str| play_as(&owner, None, track).await;
    let body = async |response: Response| {
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap();
        String::from_utf8(bytes.to_vec()).unwrap()
    };
    let before = list(&owner).await;
    assert!(
        before
            .iter()
            .any(|t| t.id == "sidecar:River.en.srt" && t.language == "en")
    );
    assert!(
        body(play("sidecar:River.en.srt").await.unwrap())
            .await
            .contains("Beside")
    );
    // A link out of the library is listed by name but never opened.
    assert!(play("sidecar:River.de.srt").await.is_err());
    for path in ["sidecar:../secret.srt", "sidecar:River.mkv", "added:x", "x"] {
        assert_eq!(
            play(path).await.unwrap_err(),
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }

    // Unique per run: the limits of a service live as long as the process.
    let source: &'static Shelf = Box::leak(Box::new(Shelf {
        files: HashMap::from([
            (
                "good",
                b"1\n00:00:01,000 --> 00:00:02,000\nGr\xfc\xdfe\n".as_slice(),
            ),
            ("bad", b"<html>no</html>"),
            ("last", line.as_bytes()),
        ]),
        left: Mutex::new(4),
    }));
    let service = Service {
        id: "library-test",
        name: "Test",
        url: "",
        source,
    };
    let get = async |user: &User, id: &str| {
        let account = Account {
            user: user.id,
            session: Session {
                username: "river".into(),
                token: "token".into(),
                base: String::new(),
            },
        };
        find::fetch(&pool, &service, &account, "movie", file, id).await
    };
    // Only results of a search can be added.
    assert_eq!(
        get(&owner, "good").await.unwrap_err().0,
        StatusCode::CONFLICT
    );
    for id in ["good", "bad", "last", "more"] {
        find::remember(
            file,
            Found {
                id: id.into(),
                language: "de".into(),
                release: "River.2022.WEB".into(),
                ..Found::default()
            },
        );
    }
    let (first, quota) = get(&owner, "good").await.unwrap();
    assert_eq!(quota.unwrap().remaining, Some(3));
    // The same result again costs nothing.
    assert_eq!(get(&owner, "good").await.unwrap().0, first);
    assert_eq!(*source.left.lock().unwrap(), 3);
    // Others neither see nor reuse it, not even administrators or a device that
    // uses the owner's account without signing in. They get their own copy.
    let added = format!("added:{first}");
    let boss = person(ids[1], true);
    let shared = || Some(Extension(hamster_auth::LocalAccess));
    let sees = |tracks: Vec<Track>| tracks.iter().any(|t| t.source == "added");
    assert!(sees(list(&owner).await));
    assert!(!sees(list(&boss).await));
    assert!(!sees(
        tracks(&pool, "movie", file, &owner, &shared())
            .await
            .unwrap()
    ));
    for (user, local) in [(&other, None), (&boss, None), (&owner, shared())] {
        let refused = play_as(user, local, &added).await;
        assert_eq!(refused.unwrap_err(), StatusCode::NOT_FOUND);
    }
    let (copy, _) = get(&other, "good").await.unwrap();
    assert_ne!(copy, first);
    assert_eq!(*source.left.lock().unwrap(), 2);
    assert_eq!(get(&owner, "bad").await.unwrap_err().0, INVALID);
    get(&owner, "last").await.unwrap();
    let refused = get(&owner, "more").await.unwrap_err();
    assert_eq!(refused.0, StatusCode::TOO_MANY_REQUESTS);
    assert!(refused.1.0["error"].as_str().unwrap().contains("used up"));

    // Nothing was written next to the video.
    let mut names: Vec<_> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["River.de.srt", "River.en.srt", "River.mkv"]);

    assert!(body(play(&added).await.unwrap()).await.contains("Grüße"));
    let set = async |user: &User, track: &str, offset| {
        timing(
            Extension(user.clone()),
            None,
            State(pool.clone()),
            Path(("movie".into(), file, track.into())),
            Json(Timing { offset }),
        )
        .await
    };
    let offset = |tracks: &[Track], id: &str| tracks.iter().find(|t| t.id == id).unwrap().offset;
    assert_eq!(set(&owner, &added, 1500).await, Ok(StatusCode::NO_CONTENT));
    assert_eq!(
        set(&owner, "sidecar:River.en.srt", -250).await,
        Ok(StatusCode::NO_CONTENT)
    );
    assert_eq!(set(&owner, "added:x", 1).await, Err(StatusCode::NOT_FOUND));
    assert_eq!(set(&owner, &added, MAX_OFFSET + 1).await, Err(INVALID));
    let mine = list(&owner).await;
    assert_eq!(offset(&mine, &added), 1500);
    assert_eq!(offset(&mine, "sidecar:River.en.srt"), -250);
    assert_eq!(set(&other, &added, 1).await, Err(StatusCode::NOT_FOUND));
    assert_eq!(offset(&list(&other).await, "sidecar:River.en.srt"), 0);
    assert_eq!(
        set(&owner, "sidecar:River.en.srt", 0).await,
        Ok(StatusCode::NO_CONTENT)
    );
    assert_eq!(offset(&list(&owner).await, "sidecar:River.en.srt"), 0);

    let delete = async |user: &User, track: &str| {
        remove(
            Extension(user.clone()),
            None,
            State(pool.clone()),
            Path(("movie".into(), file, track.into())),
        )
        .await
    };
    assert_eq!(delete(&other, &added).await, Err(StatusCode::NOT_FOUND));
    assert_eq!(delete(&boss, &added).await, Err(StatusCode::NOT_FOUND));
    assert_eq!(
        delete(&owner, "sidecar:River.en.srt").await,
        Err(StatusCode::FORBIDDEN)
    );
    assert_eq!(delete(&owner, &added).await, Ok(StatusCode::NO_CONTENT));
    assert!(!list(&owner).await.iter().any(|t| t.id == added));
    assert!(sees(list(&other).await));

    // Renaming keeps downloads. Removing the file takes them and timings along.
    std::fs::rename(folder.join("River.mkv"), folder.join("Renamed.mkv")).unwrap();
    sqlx::query("UPDATE movie_files SET relative_path='River/Renamed.mkv' WHERE id=$1")
        .bind(file)
        .execute(&pool)
        .await
        .unwrap();
    let renamed = list(&owner).await;
    assert!(renamed.iter().any(|t| t.source == "added"));
    assert!(renamed.iter().any(|t| t.id == "sidecar:River.en.srt"));
    let last = renamed.iter().find(|t| t.source == "added").unwrap();
    set(&owner, &last.id, 100).await.unwrap();
    sqlx::query("DELETE FROM movie_files WHERE id=$1")
        .bind(file)
        .execute(&pool)
        .await
        .unwrap();
    let rest: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM downloaded_subtitles WHERE file_id=$1)
              + (SELECT count(*) FROM subtitle_timings WHERE file_id=$1)",
    )
    .bind(file)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(rest, 0);
    for sql in [
        "DELETE FROM movies WHERE id=$1",
        "DELETE FROM root_folders WHERE id=$1",
    ] {
        let id = if sql.contains("movies") { movie } else { root };
        sqlx::query(sql).bind(id).execute(&pool).await.unwrap();
    }
    sqlx::query("DELETE FROM users WHERE id=ANY($1)")
        .bind(&ids)
        .execute(&pool)
        .await
        .unwrap();
}
