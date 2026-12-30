//! Custom format administration and side-effect-free release previews.
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;
mod scoring;
pub use scoring::{ReleaseScorer, evaluate_release};
use scoring::{custom_scores, matches_format};

pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/customformats", get(list).post(create))
        .route("/customformats/test", post(test))
        .route("/customformats/{id}", get(show).put(update).delete(remove))
        .route("/customformats/{id}/profile", post(assign))
        .route("/customformats/{id}/profile/{profile}", delete(unassign))
        .route("/qualityprofiles/{id}/test", post(preview))
        .route("/qualityprofiles/defaults", get(defaults))
}

pub mod bitrate;
mod decision;
pub use decision::decision;

type Error = (StatusCode, Json<Value>);
type Reply = Result<Json<Value>, Error>;
fn missing() -> Error {
    (
        StatusCode::NOT_FOUND,
        Json(json!({"error":"Format, profile or assignment not found"})),
    )
}
fn invalid() -> Error {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(json!({"error":"Check name, title and rule values"})),
    )
}
fn db(e: sqlx::Error) -> Error {
    if e.as_database_error()
        .is_some_and(|err| err.is_foreign_key_violation())
    {
        return missing();
    }
    tracing::warn!(error=%e,"Custom format query failed");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"error":"Unable to access custom formats"})),
    )
}
fn decode(field: &mut Value) {
    if let Some(raw) = field.as_str()
        && let Ok(v) = serde_json::from_str(raw)
    {
        *field = v
    }
}
async fn load(pool: &PgPool, id: Option<Uuid>) -> Result<Vec<Value>, Error> {
    let mut formats=sqlx::query_scalar::<_,Value>("SELECT jsonb_build_object('id',f.id,'name',f.name,'includeWhenRenaming',f.include_when_renaming,
 'specifications',f.specifications,'createdAt',f.created_at,'updatedAt',f.updated_at,
 'qualityProfiles',COALESCE((SELECT jsonb_agg(jsonb_build_object('id',p.id,'name',p.name,'score',a.score) ORDER BY p.name)
 FROM quality_profile_custom_formats a JOIN quality_profiles p ON a.quality_profile_id=p.id WHERE a.custom_format_id=f.id),'[]'::jsonb))
 FROM custom_formats f WHERE $1::uuid IS NULL OR f.id=$1 ORDER BY f.name, f.id")
 .bind(id).fetch_all(pool).await.map_err(db)?;
    for f in &mut formats {
        decode(&mut f["specifications"])
    }
    Ok(formats)
}
async fn list(State(pool): State<PgPool>) -> Result<Json<Vec<Value>>, Error> {
    Ok(Json(load(&pool, None).await?))
}
async fn show(State(pool): State<PgPool>, Path(id): Path<Uuid>) -> Reply {
    load(&pool, Some(id))
        .await?
        .pop()
        .map(Json)
        .ok_or_else(missing)
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Format {
    name: String,
    include_when_renaming: Option<bool>,
    specifications: Vec<Rule>,
}
#[derive(Deserialize, Serialize)]
struct Rule {
    name: String,
    implementation: String,
    value: String,
    required: bool,
    negate: bool,
}
fn validate(f: &Format) -> Result<Value, Error> {
    let valid = |s: &str| !s.trim().is_empty() && s.chars().count() <= 255 && !s.contains('\0');
    if !valid(&f.name)
        || !(1..=64).contains(&f.specifications.len())
        || f.specifications.iter().any(|r| {
            !valid(&r.name)
                || r.value.trim().is_empty()
                || r.value.len() > 1024
                || r.value.contains('\0')
                || !matches!(
                    r.implementation.as_str(),
                    "contains"
                        | "notContains"
                        | "resolution"
                        | "source"
                        | "codec"
                        | "language"
                        | "releaseGroup"
                )
        })
    {
        return Err(invalid());
    }
    Ok(json!(f.specifications))
}
async fn create(
    State(pool): State<PgPool>,
    Json(f): Json<Format>,
) -> Result<(StatusCode, Json<Value>), Error> {
    let specs = validate(&f)?;
    let id=sqlx::query_scalar("INSERT INTO custom_formats(name,include_when_renaming,specifications,created_at) VALUES($1,$2,$3,now()) RETURNING id")
 .bind(f.name.trim()).bind(f.include_when_renaming.unwrap_or_default()).bind(specs).fetch_one(&pool).await.map_err(db)?;
    Ok((StatusCode::CREATED, show(State(pool), Path(id)).await?))
}
async fn update(State(pool): State<PgPool>, Path(id): Path<Uuid>, Json(f): Json<Format>) -> Reply {
    let specs = validate(&f)?;
    sqlx::query("UPDATE custom_formats SET name=$2,include_when_renaming=COALESCE($3,include_when_renaming),specifications=$4,updated_at=now() WHERE id=$1")
 .bind(id).bind(f.name.trim()).bind(f.include_when_renaming).bind(specs).execute(&pool).await.map_err(db)?;
    show(State(pool), Path(id)).await
}
async fn remove(State(pool): State<PgPool>, Path(id): Path<Uuid>) -> Result<StatusCode, Error> {
    deleted(
        sqlx::query("DELETE FROM custom_formats WHERE id=$1")
            .bind(id)
            .execute(&pool)
            .await
            .map_err(db)?
            .rows_affected(),
    )
}
fn deleted(count: u64) -> Result<StatusCode, Error> {
    if count == 0 {
        Err(missing())
    } else {
        Ok(StatusCode::NO_CONTENT)
    }
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Assignment {
    quality_profile_id: Uuid,
    score: i32,
}
async fn assign(
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    Json(a): Json<Assignment>,
) -> Reply {
    sqlx::query("INSERT INTO quality_profile_custom_formats(custom_format_id,quality_profile_id,score,created_at)
 VALUES($1,$2,$3,now()) ON CONFLICT(quality_profile_id,custom_format_id) DO UPDATE SET score=EXCLUDED.score")
 .bind(id).bind(a.quality_profile_id).bind(a.score).execute(&pool).await.map_err(db)?;
    Ok(Json(json!(a)))
}
async fn unassign(
    State(pool): State<PgPool>,
    Path((id, p)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, Error> {
    deleted(sqlx::query("DELETE FROM quality_profile_custom_formats WHERE custom_format_id=$1 AND quality_profile_id=$2").bind(id).bind(p).execute(&pool).await.map_err(db)?.rows_affected())
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Sample {
    release_title: String,
    custom_format_id: Option<Uuid>,
    quality_profile_id: Option<Uuid>,
}
fn check_title(title: &str) -> Result<(), Error> {
    if title.trim().is_empty() || title.len() > 4096 {
        Err(invalid())
    } else {
        Ok(())
    }
}
async fn test(State(pool): State<PgPool>, Json(sample): Json<Sample>) -> Reply {
    let title = sample.release_title;
    check_title(&title)?;
    if let Some(id) = sample.custom_format_id {
        let Json(f) = show(State(pool), Path(id)).await?;
        return Ok(Json(
            json!({"matches":matches_format(&title,&f),"formatName":f["name"]}),
        ));
    }
    if let Some(id) = sample.quality_profile_id {
        let (_, formats) = profile_context(&pool, id)
            .await
            .map_err(db)?
            .ok_or_else(missing)?;
        let (matches, total) = custom_scores(&title, &formats);
        return Ok(Json(
            json!({"matches":matches,"totalScore":total,"rejected":total < -100}),
        ));
    }
    let results = load(&pool, None)
        .await?
        .iter()
        .map(|f| json!({"id":f["id"],"name":f["name"],"matches":matches_format(&title,f)}))
        .collect();
    Ok(Json(Value::Array(results)))
}
/// Media types that carry a quality profile.
pub const PROFILE_MEDIA: [&str; 4] = ["movies", "tv", "music", "books"];

/// The profile a new title gets when none is chosen: the user's saved default
/// when it fits the media type, else the first compatible profile.
/// Profiles for one media type come before profiles for all of them.
pub async fn default_profile<'c, E: sqlx::PgExecutor<'c>>(
    conn: E,
    media: &str,
    user: Option<Uuid>,
) -> Result<Option<Uuid>, sqlx::Error> {
    macro_rules! pick {
        ($saved:literal) => {
            concat!(
                "SELECT id FROM quality_profiles WHERE media_type=$1 OR media_type IS NULL ORDER BY ",
                $saved,
                "media_type NULLS LAST,created_at,id LIMIT 1"
            )
        };
    }
    let query = match user {
        Some(user) => sqlx::query_scalar(pick!(
            "coalesce(id=(SELECT default_quality_profile_id FROM user_settings WHERE user_id=$2),false) DESC,"
        ))
        .bind(media)
        .bind(user),
        None => sqlx::query_scalar(pick!("")).bind(media),
    };
    query.fetch_optional(conn).await
}

/// `{"movies": id, "tv": id, ...}` so clients preselect what the server would apply.
async fn defaults(
    State(pool): State<PgPool>,
    user: Option<axum::Extension<hamster_auth::User>>,
) -> Reply {
    let user = user.map(|u| u.id);
    let mut out = serde_json::Map::new();
    for media in PROFILE_MEDIA {
        let id = default_profile(&pool, media, user).await.map_err(db)?;
        out.insert(media.into(), json!(id));
    }
    Ok(Json(Value::Object(out)))
}
/// Load once per profile, then score as many release titles as needed.
pub async fn profile_context(
    pool: &PgPool,
    id: Uuid,
) -> Result<Option<(Value, Vec<Value>)>, sqlx::Error> {
    let row=sqlx::query_scalar::<_,Value>("SELECT jsonb_build_object('name',name,'mediaType',media_type,'items',items,'requirements',requirements,'minSizeMb',min_size_mb,'maxSizeMb',max_size_mb,
 'formats', (SELECT jsonb_agg(jsonb_build_object('id',f.id,'name',f.name,'score',a.score,'specifications',f.specifications) ORDER BY f.name)
 FROM quality_profile_custom_formats a JOIN custom_formats f ON a.custom_format_id=f.id WHERE a.quality_profile_id=p.id)) FROM quality_profiles p WHERE id=$1")
 .bind(id).fetch_optional(pool).await?;
    Ok(row.map(|mut p| {
        decode(&mut p["items"]);
        decode(&mut p["requirements"]);
        let mut formats = match p["formats"].take() {
            Value::Array(a) => a,
            _ => vec![],
        };
        for f in &mut formats {
            decode(&mut f["specifications"])
        }
        (p, formats)
    }))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Preview {
    title: String,
    media_type: Option<String>,
    #[serde(default)]
    size: u64,
}
async fn preview(
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    Json(sample): Json<Preview>,
) -> Reply {
    check_title(&sample.title)?;
    let (p, formats) = profile_context(&pool, id)
        .await
        .map_err(db)?
        .ok_or_else(missing)?;
    let media = sample
        .media_type
        .as_deref()
        .or(p["mediaType"].as_str())
        .unwrap_or("movies");
    if !matches!(media, "movies" | "music" | "tv" | "books") {
        return Err(invalid());
    }
    Ok(Json(evaluate_release(
        &sample.title,
        media,
        sample.size,
        &p,
        &formats,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rule_groups_tokens_and_negation() {
        let f = json!({"specifications":[
        {"implementation":"resolution","value":"1080p","required":true},
        {"implementation":"source","value":"cam","negate":true,"required":true},
        {"implementation":"source","value":"web"},
        {"implementation":"codec","value":"x265"},
        {"implementation":"releaseGroup","value":"group[0-9]"}
        ]});
        assert!(!matches_format("Infinity.Nights.UHD.1080p-TS", &f));
        assert!(matches_format("Infinity.Nights.UHD.1080p_NF-TS", &f));
        assert!(matches_format("Film.1080p_HEVC", &f));
        assert!(matches_format("Film.1080p-GROUP4", &f));
        assert!(!matches_format("Film.1080p.HDTS.HEVC", &f));
        assert!(!matches_format("Film.720p.HEVC", &f));
        assert!(matches_format(
            "Film.[",
            &json!({"specifications":[{"implementation":"contains","value":"["}]})
        ));
    }
    #[test]
    fn language_claims_and_profile_requirements() {
        let p = json!({"items":[{"id":5,"allowed":true}],"requirements":{"requiredAudioLanguages":["de"],"minAudioChannels":6,"blockHardcodedSubs":true}});
        let result = evaluate_release(
            "The.Italian.Job.2003.GERMAN.DL.WEB-DL.1080p.VOSTFR.x265.DDP5.1-GRP",
            "movies",
            0,
            &p,
            &[],
        );
        assert_eq!(result["accepted"], true, "{result}");
        assert_eq!(result["quality"]["languages"], json!(["de"]));
        assert_eq!(result["quality"]["subtitleLanguages"], json!(["fr"]));
        assert_eq!(result["quality"]["audioChannels"], 6);
        assert_eq!(result["quality"]["isMultiAudio"], true);
        assert_eq!(result["score"], 1055);
        let rejected =
            evaluate_release("Film.2024.French.1080p.HC.WEB.AAC2.0", "movies", 0, &p, &[]);
        assert_eq!(rejected["rejections"].as_array().unwrap().len(), 3);
        assert_eq!(
            evaluate_release("Film.1080p.HDTS", "movies", 0, &p, &[])["accepted"],
            false
        );
        assert_eq!(
            evaluate_release("Film.WEB.h264", "movies", 0, &p, &[])["accepted"],
            false
        );
    }
    #[test]
    fn other_media_size_and_score() {
        let p = json!({"items":[{"id":1,"allowed":true}],"minSizeMb":2,"maxSizeMb":4});
        for (title, media) in [("Artist.FLAC", "music"), ("Novel.epub", "books")] {
            assert_eq!(evaluate_release(title, media, 0, &p, &[])["score"], 1000);
            assert_eq!(
                evaluate_release(title, media, 1, &p, &[])["accepted"],
                false
            );
            assert_eq!(
                evaluate_release(title, media, 4 << 20, &p, &[])["accepted"],
                true
            );
            assert_eq!(
                evaluate_release(title, media, 5 << 20, &p, &[])["accepted"],
                false
            );
        }
    }
    #[test]
    fn a_missing_source_ranks_last_within_its_quality() {
        let items: Vec<_> = [4, 5, 7, 8]
            .map(|id| json!({"id":id,"allowed":true}))
            .into();
        let p = json!({"items":items,"requirements":{"preferredAudioCodecs":["Atmos"]}});
        let check = |rest: &str| {
            let name = format!("North.Harbor.2026.{rest}-GRP");
            evaluate_release(&name, "movies", 0, &p, &[])
        };
        let score = |rest: &str| check(rest)["score"].as_i64().unwrap();
        let bare = "1080p.Atmos.TrueHD.7.1.DV.10bit.PROPER.MULTi.x265";
        assert!(score(bare) < score("1080p.WEBRip.x264"));
        assert!(score("1080p.x264") > score("1080p.HDTV.Atmos.7.1.x264"));
        assert!(score("2160p.x265") > score("1080p.WEB-DL.Atmos.7.1.x264"));
        let row = check("1080p.HDRip.x264");
        assert_eq!(row["accepted"], true);
        assert_eq!(
            row["notes"],
            json!(["Source not stated. Ranked below releases that name Web as their source."])
        );
        assert!(
            check("720p.x264")["notes"][0]
                .as_str()
                .unwrap()
                .contains("name HDTV")
        );
        for stated in ["1080p.WEB.x264", "1080p.AMZN.x264", "1080p.HDTV.x264"] {
            assert_eq!(check(stated)["notes"], json!([]), "{stated}");
        }
        // Music and books have no such source.
        let song = json!({"items":[{"id":1,"allowed":true}]});
        let row = evaluate_release("Artist.Album.FLAC", "music", 0, &song, &[]);
        assert_eq!((&row["score"], &row["notes"]), (&json!(1000), &json!([])));
    }
    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL with the Hamster schema"]
    async fn new_titles_get_the_saved_or_first_compatible_profile() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
            .await
            .unwrap();
        sqlx::raw_sql(
            "CREATE TEMP TABLE quality_profiles (LIKE public.quality_profiles INCLUDING ALL);
             CREATE TEMP TABLE user_settings (LIKE public.user_settings INCLUDING DEFAULTS);",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(default_profile(&pool, "movies", None).await.unwrap(), None);
        let add = |name: &'static str, media: Option<&'static str>, age: i32| {
            sqlx::query_scalar::<_, Uuid>(
                "INSERT INTO quality_profiles(name,media_type,cutoff,created_at)
                VALUES($1,$2,1,now()-make_interval(mins=>$3)) RETURNING id",
            )
            .bind(name)
            .bind(media)
            .bind(age)
        };
        let any = add("Any", None, 30).fetch_one(&pool).await.unwrap();
        let hd = add("HD-1080p", Some("movies"), 20)
            .fetch_one(&pool)
            .await
            .unwrap();
        let uhd = add("Ultra-HD", Some("movies"), 10)
            .fetch_one(&pool)
            .await
            .unwrap();
        let tv = add("HD-1080p", Some("tv"), 0)
            .fetch_one(&pool)
            .await
            .unwrap();
        // A profile for one media type beats an older one for all, then the oldest wins.
        assert_eq!(
            default_profile(&pool, "movies", None).await.unwrap(),
            Some(hd)
        );
        assert_eq!(
            default_profile(&pool, "music", None).await.unwrap(),
            Some(any)
        );
        let user = Uuid::new_v4();
        // Without settings, or with a saved default for another media type, fall back.
        assert_eq!(
            default_profile(&pool, "movies", Some(user)).await.unwrap(),
            Some(hd)
        );
        sqlx::raw_sql(&format!("INSERT INTO user_settings(user_id,default_quality_profile_id,created_at) VALUES('{user}','{tv}',now())"))
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            default_profile(&pool, "movies", Some(user)).await.unwrap(),
            Some(hd)
        );
        assert_eq!(
            default_profile(&pool, "tv", Some(user)).await.unwrap(),
            Some(tv)
        );
        sqlx::query("UPDATE user_settings SET default_quality_profile_id=$1")
            .bind(uhd)
            .execute(&pool)
            .await
            .unwrap();
        let me = hamster_auth::User {
            id: user,
            full_name: None,
            email: "admin@example.test".into(),
            is_admin: true,
        };
        let Json(out) = defaults(State(pool.clone()), Some(axum::Extension(me)))
            .await
            .unwrap();
        assert_eq!(out, json!({"movies":uhd,"tv":tv,"music":any,"books":any}));
        let Json(out) = defaults(State(pool.clone()), None).await.unwrap();
        assert_eq!(out["movies"], json!(hd));
    }
    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL with the Hamster schema"]
    async fn format_round_trip() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
            .await
            .unwrap();
        sqlx::raw_sql("CREATE TEMP TABLE custom_formats (LIKE public.custom_formats INCLUDING ALL);
 CREATE TEMP TABLE quality_profiles (LIKE public.quality_profiles INCLUDING ALL);
 CREATE TEMP TABLE quality_profile_custom_formats (LIKE public.quality_profile_custom_formats INCLUDING ALL);").execute(&pool).await.unwrap();
        let idp:Uuid=sqlx::query_scalar("INSERT INTO quality_profiles(name,media_type,cutoff,items,created_at) VALUES('Preview','movies',5,$1,now()) RETURNING id").bind(json!([{"id":5,"allowed":true}])).fetch_one(&pool).await.unwrap();
        let format = |name: &str| {
            Json(Format {
                name: name.into(),
                include_when_renaming: None,
                specifications: vec![Rule {
                    name: "Tag".into(),
                    implementation: "language".into(),
                    value: "de".into(),
                    required: true,
                    negate: false,
                }],
            })
        };
        let state = || State(pool.clone());
        let (_, Json(new)) = create(state(), format("Original")).await.unwrap();
        let id = serde_json::from_value(new["id"].clone()).unwrap();
        let _ = update(state(), Path(id), format("German")).await.unwrap();
        let title = "Film.2024.1080p.WEB.German";
        for score in [10, -101] {
            let _ = assign(
                state(),
                Path(id),
                Json(Assignment {
                    quality_profile_id: idp,
                    score,
                }),
            )
            .await
            .unwrap();
            let Json(out) = test(
                state(),
                Json(Sample {
                    release_title: title.into(),
                    custom_format_id: None,
                    quality_profile_id: Some(idp),
                }),
            )
            .await
            .unwrap();
            assert_eq!(out["totalScore"], score);
            assert_eq!(out["rejected"], score < -100);
            let Json(out) = preview(
                state(),
                Path(idp),
                Json(Preview {
                    title: title.into(),
                    media_type: None,
                    size: 0,
                }),
            )
            .await
            .unwrap();
            assert_eq!(out["accepted"], score >= 0, "{out}");
            assert_eq!(out["customFormats"][0]["name"], "German");
            assert_eq!(out["score"], 995 + score);
        }
        assert_eq!(
            list(state()).await.unwrap().0[0]["qualityProfiles"][0]["score"],
            -101
        );
        unassign(state(), Path((id, idp))).await.unwrap();
        remove(state(), Path(id)).await.unwrap();
        assert!(list(state()).await.unwrap().0.is_empty());
    }
}
