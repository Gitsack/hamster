use super::*;
use providers::{audible, comicvine, mangadex, musicbrainz};
use sqlx::postgres::PgPoolOptions;

const MANGA: &str = "32d76d19-8a05-4db0-9fc2-e0b0648fe9d0";
const FILE: &str = "26dd2770-d383-42e9-a42b-32765a4d99c8.png";

#[test]
fn reads_provider_responses() {
    let found = mangadex::matches(&json!({"data":[{"id":MANGA,"attributes":{
        "title":{"ja-ro":"Ore dake"},"description":{"en":"One <b>line</b>"},"year":2018,"lastVolume":"14"},
        "relationships":[{"type":"author","attributes":{"name":"Chugong"}},
            {"type":"cover_art","attributes":{"fileName":FILE}}]},
        {"id":MANGA,"attributes":{"title":{"en":"No cover"}},"relationships":[
            {"type":"cover_art","attributes":{"fileName":"../../x.jpg"}}]}]}))
    .unwrap();
    assert_eq!(found[0].title, "Ore dake");
    assert_eq!(found[0].creator.as_deref(), Some("Chugong"));
    assert_eq!(found[0].overview.as_deref(), Some("One line"));
    assert_eq!(found[0].issues, Some(14));
    let cover = found[0].image.clone();
    assert!(cover.as_deref().unwrap().ends_with(FILE));
    assert!(image(cover).is_ok());
    assert_eq!(found[1].image, None);

    let mut volumes = Default::default();
    let id = Uuid::parse_str(MANGA).unwrap();
    let rows = json!([{"attributes":{"volume":"2","locale":"en","fileName":FILE}},
        {"attributes":{"volume":null,"fileName":FILE}},{"attributes":{"volume":"1.5","fileName":FILE}}]);
    mangadex::covers(id, rows.as_array().unwrap(), &mut volumes);
    mangadex::chapters(&json!({"volumes":{"1":{},"none":{},"2":{}}}), &mut volumes);
    // A manga without chapters returns a list instead of an object.
    mangadex::chapters(&json!({"volumes":[]}), &mut volumes);
    let list = mangadex::entries(volumes);
    assert_eq!(
        list.iter().map(|e| e.issue).collect::<Vec<_>>(),
        [Issue::Volume(1), Issue::Volume(2)]
    );
    assert!(list[0].image.is_none() && list[1].image.is_some());

    let comics = json!({"results":[
        {"id":7,"name":"Saga","start_year":"2012","count_of_issues":2,"publisher":{"name":"Image"},
         "image":{"medium_url":"https://comicvine.gamespot.com/a/uploads/scale_medium/1.jpg"}}]});
    let volume = comicvine::volumes(&comics).unwrap().remove(0);
    assert_eq!(volume.provider_id, "comicvine:7");
    assert_eq!(volume.year, Some(2012));
    let list = comicvine::entries(&json!({"results":[
        {"issue_number":"1","name":"One","cover_date":"2012-03-01","store_date":null},
        {"issue_number":"1.MU"},{"issue_number":"2","cover_date":"2012-04-00"}]}));
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].date.as_deref(), Some("2012-03-01"));
    assert_eq!(list[1].date, None);

    let audio = audible::parse(&json!({"products":[{"asin":"B0","title":"Dune",
        "authors":[{"name":"Frank Herbert"}],"narrators":[{"name":"A"},{"name":"B"}],
        "runtime_length_min":1262,"release_date":"2006-12-31",
        "product_images":{"500":"https://m.media-amazon.com/images/I/1.jpg"}},{"asin":"B1"}]}))
    .unwrap();
    assert_eq!(audio.len(), 1);
    assert_eq!(audio[0].narrator.as_deref(), Some("A, B"));
    assert_eq!(audio[0].duration_minutes, Some(1262));

    let videos = musicbrainz::parse(&json!({"recordings":[
        {"id":MANGA,"title":"Sabotage","video":true,"length":181000,"first-release-date":"1994-01",
         "artist-credit":[{"name":"Beastie Boys"}]},
        {"id":MANGA,"title":"Audio","video":false,"artist-credit":[{"name":"X"}]}]}))
    .unwrap();
    assert_eq!(videos.len(), 1);
    assert_eq!(videos[0].duration_minutes, Some(3));
    assert_eq!(
        musicbrainz::query("AC/DC \"T.N.T\"")
            .unwrap()
            .matches("AND")
            .count(),
        5
    );
    assert_eq!(musicbrainz::query("*?"), None);
}

#[test]
fn rejects_foreign_identifiers_and_covers() {
    assert!(providers::check(Series::Manga, &format!("mangadex:{MANGA}")).is_ok());
    for (kind, id) in [
        (Series::Manga, "mangadex:../x"),
        (Series::Comic, "comicvine:0"),
        (Series::Magazine, "comicvine:1"),
        (Series::Comic, "4"),
    ] {
        assert!(providers::check(kind, id).is_err(), "{id}");
    }
    for url in [
        "https://example.com/a.jpg",
        "file:///x",
        "/api/v1/playback/artwork/mangadex/../x",
    ] {
        assert!(image(Some(url.into())).is_err(), "{url}");
    }
    assert!(!covers::name("x.jpg") && !covers::name(&format!("{FILE}.exe")));
}

fn new<T: serde::de::DeserializeOwned>(value: Value) -> Json<T> {
    Json(serde_json::from_value(value).unwrap())
}
async fn body(result: Result<(StatusCode, Json<Value>), Error>) -> Value {
    result.map_err(|(_, e)| e.0).unwrap().1.0
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated test database"]
async fn additions_use_the_migrated_schema() -> Result<(), sqlx::Error> {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await?;
    sqlx::raw_sql("SET search_path=pg_temp,pg_catalog")
        .execute(&pool)
        .await?;
    for name in [
        "root_folders",
        "quality_profiles",
        "movies",
        "books",
        "book_files",
        "authors",
        "downloads",
        "history",
        "blacklisted_releases",
        "media_tags",
    ] {
        sqlx::raw_sql(&format!(
            "CREATE TEMP TABLE {name} (LIKE public.{name} INCLUDING ALL)"
        ))
        .execute(&pool)
        .await?;
    }
    let root = |media: &'static str| {
        sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO root_folders(name,path,media_type,created_at) VALUES($1,'/'||$1,$1,now()) RETURNING id",
        )
        .bind(media)
    };
    let books = root("books").fetch_one(&pool).await?;
    let movies = root("movies").fetch_one(&pool).await?;
    let state = || State(pool.clone());
    // Requests without a profile get the library default instead of null.
    let ebook: Uuid = sqlx::query_scalar(
        "INSERT INTO quality_profiles(name,media_type,cutoff,created_at) VALUES('eBook','books',1,now()) RETURNING id",
    )
    .fetch_one(&pool)
    .await?;

    // A magazine has no provider, so its issues are entered by hand.
    let magazine =
        json!({"kind":"magazine","title":"Der Spiegel","rootFolderId":books,"issues":"52/2026"});
    let id = body(add_series(state(), None, new(magazine.clone())).await).await["id"].clone();
    let id: Uuid = serde_json::from_value(id).unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, Option<Uuid>>("SELECT quality_profile_id FROM authors WHERE id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await?,
        Some(ebook)
    );
    assert_eq!(
        add_series(state(), None, new(magazine))
            .await
            .unwrap_err()
            .0,
        StatusCode::CONFLICT
    );
    let more = |issues: &str| {
        Json(MoreIssues {
            issues: issues.into(),
            requested: true,
        })
    };
    let reply = add_issues(state(), Path(id), more("2026-12-24, 52/2026"))
        .await
        .map_err(|e| e.1.0)
        .unwrap();
    assert_eq!(reply.0["added"], 1);
    let rows = sqlx::query_as::<_, (String, String, String, bool, Option<String>)>(
        "SELECT kind,issue,title,requested,release_date::text FROM books ORDER BY issue",
    )
    .fetch_all(&pool)
    .await?;
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.0 == "magazine" && r.3));
    assert!(rows.iter().any(|r| r.4.as_deref() == Some("2026-12-24")));
    assert!(
        add_issues(state(), Path(id), more("nonsense"))
            .await
            .is_err()
    );

    // A background refresh leaves cancelled requests alone.
    sqlx::query("UPDATE books SET requested=false")
        .execute(&pool)
        .await?;
    {
        let mut conn = pool.acquire().await?;
        let list = vec![Issue::parse(Series::Magazine, "2026-12-24").unwrap().into()];
        let count = store::issues(&mut conn, id, Series::Magazine, "X", &list, true, false)
            .await
            .map_err(|e| e.1.0)
            .unwrap();
        assert_eq!(count, 0);
    }
    let open: i64 = sqlx::query_scalar("SELECT count(*) FROM books WHERE requested")
        .fetch_one(&pool)
        .await?;
    assert_eq!(open, 0);

    // Files protect a series from removal.
    sqlx::query("UPDATE books SET has_file=true WHERE issue='2026-12-24'")
        .execute(&pool)
        .await?;
    let confirm = || Json(Removal { confirm: true });
    assert_eq!(
        remove_series(state(), Path(id), confirm())
            .await
            .unwrap_err()
            .0,
        StatusCode::CONFLICT
    );
    sqlx::query("UPDATE books SET has_file=false")
        .execute(&pool)
        .await?;
    assert!(remove_series(state(), Path(id), confirm()).await.is_ok());

    // An audiobook joins the author of its ebook.
    let author: Uuid = sqlx::query_scalar(
        "INSERT INTO authors(name,created_at) VALUES('Frank Herbert',now()) RETURNING id",
    )
    .fetch_one(&pool)
    .await?;
    let ebook: Uuid = sqlx::query_scalar(
        "INSERT INTO books(author_id,title,created_at) VALUES($1,'Dune',now()) RETURNING id",
    )
    .bind(author)
    .fetch_one(&pool)
    .await?;
    let edition = json!({"bookId":ebook,"narrator":"Simon Vance","durationMinutes":1262});
    body(add_audiobook(state(), None, new(edition)).await).await;
    let same = json!({"title":"dune","author":"frank herbert","rootFolderId":books});
    assert_eq!(
        add_audiobook(state(), None, new(same)).await.unwrap_err().0,
        StatusCode::CONFLICT
    );
    let other = json!({"title":"Emma","author":"Jane Austen","rootFolderId":movies});
    assert!(add_audiobook(state(), None, new(other)).await.is_err());

    let video =
        json!({"title":"Sabotage","artist":"Beastie Boys","year":1994,"rootFolderId":movies});
    body(add_video(state(), None, new(video.clone())).await).await;
    assert_eq!(
        add_video(state(), None, new(video)).await.unwrap_err().0,
        StatusCode::CONFLICT
    );
    let (title, kind): (String, String) = sqlx::query_as("SELECT title,kind FROM movies")
        .fetch_one(&pool)
        .await?;
    assert_eq!(
        (title.as_str(), kind.as_str()),
        ("Beastie Boys - Sabotage", "music_video")
    );
    Ok(())
}
