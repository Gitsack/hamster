use super::*;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct Search {
    q: String,
    sort: String,
    artist: String,
    offset: u32,
    limit: Option<u32>,
}
impl Search {
    fn validate(&self) -> Result<(), Error> {
        if self.q.chars().count() > 200 || self.artist.chars().count() > 200 {
            return Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({"error":"Search terms must be 200 characters or fewer."})),
            ));
        }
        Ok(())
    }
}

async fn list(
    pool: &PgPool,
    album: Option<Uuid>,
    search: Search,
) -> Result<Json<Vec<Value>>, Error> {
    search.validate()?;
    sqlx::query_scalar(include_str!("files.sql"))
        .bind(album)
        .bind(search.q.trim())
        .bind(search.limit.map(|n| i64::from(n.clamp(1, 100))))
        .bind(i64::from(search.offset))
        .bind(search.sort)
        .fetch_all(pool)
        .await
        .map(Json)
        .map_err(database)
}

pub(super) async fn files(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Query(search): Query<Search>,
) -> Result<Json<Vec<Value>>, Error> {
    list(&pool, None, search).await
}

pub(super) async fn album_files(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Path(id): Path<String>,
) -> Result<Json<Vec<Value>>, Error> {
    let album = Uuid::parse_str(&id).map_err(|_| missing("Album"))?;
    if !sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT FROM albums WHERE id=$1)")
        .bind(album)
        .fetch_one(&pool)
        .await
        .map_err(database)?
    {
        return Err(missing("Album"));
    }
    list(&pool, Some(album), Search::default()).await
}

fn normalize(title: &str) -> String {
    title
        .nfd()
        .filter(|c| !is_combining_mark(*c))
        .collect::<String>()
        .to_lowercase()
        .replace('&', " and ")
        .replace(['\'', '’', '`'], "")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn uuid(value: &Value) -> Option<Uuid> {
    value.as_str()?.parse().ok()
}

fn recordings(data: &Value) -> Vec<Value> {
    data["recordings"].as_array().into_iter().flatten().take(25).filter_map(|record| {
        let credit=&record["artist-credit"][0];
        let release=record["releases"].as_array().into_iter().flatten()
            .filter(|r|uuid(&r["release-group"]["id"]).is_some())
            .min_by_key(|r|r["release-group"]["primary-type"]!="Single");
        let group=release.map(|r|&r["release-group"]);
        Some(json!({
            "musicbrainzId":uuid(&record["id"])?,
            "title":record["title"].as_str()?,
            "artistName":credit["name"].as_str().unwrap_or_default(),
            "artistMusicbrainzId":credit["artist"]["id"].as_str().unwrap_or_default(),
            "albumTitle":group.and_then(|g|g["title"].as_str()).or_else(||release.and_then(|r|r["title"].as_str())),
            "albumMusicbrainzId":group.and_then(|g|uuid(&g["id"])),
            "duration":record["length"].as_u64().filter(|n|*n>0).map(|n|n.saturating_add(500)/1000),
            "inLibrary":false
        }))
    }).collect()
}

// Recording, release group, track title and the local album/file IDs.
type Owned = (Option<Uuid>, Option<Uuid>, String, Uuid, Option<Uuid>);
fn mark_owned(hit: &mut Value, owned: &[Owned]) {
    let recording = uuid(&hit["musicbrainzId"]);
    let group = uuid(&hit["albumMusicbrainzId"]);
    let title = normalize(hit["title"].as_str().unwrap_or_default());
    let found = owned
        .iter()
        .find(|row| recording.is_some() && row.0 == recording)
        .or_else(|| {
            owned
                .iter()
                .find(|row| group.is_some() && row.1 == group && normalize(&row.2) == title)
        });
    if let Some(row) = found {
        hit["inLibrary"] = json!(true);
        hit["albumId"] = json!(row.3);
        hit["fileId"] = json!(row.4);
    }
}

pub(super) async fn search(
    _: Extension<User>,
    State(pool): State<PgPool>,
    Query(search): Query<Search>,
) -> Result<Json<Vec<Value>>, Error> {
    search.validate()?;
    let q = search.q.trim();
    if q.chars().count() < 2 {
        return Ok(Json(vec![]));
    }
    let data = hamster_discovery::recording_search(q, search.artist.trim()).await?;
    let mut hits = recordings(&data);
    if !hits.is_empty() {
        let ids = |key: &str| {
            hits.iter()
                .filter_map(|hit| uuid(&hit[key]))
                .collect::<Vec<_>>()
        };
        let owned = sqlx::query_as::<_, Owned>(include_str!("owned.sql"))
            .bind(ids("musicbrainzId"))
            .bind(ids("albumMusicbrainzId"))
            .fetch_all(&pool)
            .await
            .map_err(database)?;
        for hit in &mut hits {
            mark_owned(hit, &owned);
        }
    }
    Ok(Json(hits))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn singles_are_preferred_and_exact_recording_wins() {
        let recording = Uuid::new_v4();
        let group = Uuid::new_v4();
        let mut hits = recordings(
            &json!({"recordings":[{"title":"L’été & You","id":recording,"length":62500,"artist-credit":[{"name":"Sky"}],
            "releases":[{"release-group":{"id":Uuid::new_v4(),"title":"Collection"}},{"title":"Song","release-group":{"id":group,"primary-type":"Single"}}]},
            {"title":"No releases","id":Uuid::new_v4()}]}),
        );
        assert_eq!(hits[0]["albumTitle"], "Song");
        assert_eq!(hits[0]["duration"], 63);
        assert_eq!(hits[0]["artistName"], "Sky");
        assert_eq!(hits[1]["albumTitle"], Value::Null);
        let mut owned = vec![(
            None,
            Some(group),
            "Lete and You".into(),
            Uuid::new_v4(),
            Some(Uuid::new_v4()),
        )];
        mark_owned(&mut hits[0], &owned);
        assert_eq!(hits[0]["fileId"], json!(owned[0].4));
        owned.push((Some(recording), None, "Other".into(), Uuid::new_v4(), None));
        mark_owned(&mut hits[0], &owned);
        assert_eq!(hits[0]["albumId"], json!(owned[1].3));
        mark_owned(&mut hits[1], &owned);
        assert_eq!(hits[1]["inLibrary"], false);
    }
}
