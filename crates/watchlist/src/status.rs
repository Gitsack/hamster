//! Library state for a page of provider results in one query, so search and
//! Explore cards can show a badge and a one-click action without a request per card.
use super::*;
use axum::extract::Query;

const SECTIONS: [(&str, &str); 6] = [
    ("movies", "movies"),
    ("tvshows", "tv"),
    ("albums", "music"),
    ("artists", "music"),
    ("books", "books"),
    ("authors", "books"),
];

/// A GET, so read-only servers answer too. Provider IDs never contain commas.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Lookup {
    section: String,
    ids: String,
}

/// Downloads win over files, so a running upgrade still offers progress.
pub(super) fn label(files: i32, total: i32, wanted: bool, downloading: bool) -> &'static str {
    if downloading {
        "downloading"
    } else if total > 0 && files >= total {
        "available"
    } else if files > 0 {
        "partial"
    } else if wanted {
        "requested"
    } else {
        "missing"
    }
}

pub(super) async fn lookup(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Query(input): Query<Lookup>,
) -> Result<Json<Value>, StatusCode> {
    let Some((section, media)) = SECTIONS.into_iter().find(|(s, _)| *s == input.section) else {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    };
    let ids: Vec<&str> = input.ids.split(',').collect();
    if ids.len() > 100
        || ids
            .iter()
            .any(|id| id.is_empty() || id.len() > 255 || id.chars().any(char::is_control))
    {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let rows = sqlx::query_as::<_, (String, Option<Uuid>, i32, i32, bool, Option<Uuid>)>(
        include_str!("status.sql"),
    )
    .bind(section)
    .bind(&ids)
    .fetch_all(&pool)
    .await
    .map_err(db)?;
    let mut items = serde_json::Map::new();
    for (key, id, files, total, wanted, download) in rows {
        if id.is_none() && !wanted {
            continue;
        }
        items.insert(
            key,
            json!({"status":label(files,total,wanted,download.is_some()),"libraryId":id,
                "downloadId":download,"files":files,"total":total}),
        );
    }
    // The same order household approvals use: the admin's saved default, then the
    // most specific and oldest compatible profile and folder.
    let defaults = if user.is_admin {
        sqlx::query_scalar::<_, Value>(
            "SELECT json_build_object(
                'rootFolderId',(SELECT r.id FROM root_folders r WHERE r.media_type=$1 OR r.media_type IS NULL
                    ORDER BY r.media_type NULLS LAST,r.created_at,r.id LIMIT 1),
                'qualityProfileId',(SELECT q.id FROM quality_profiles q WHERE q.media_type=$1 OR q.media_type IS NULL
                    ORDER BY (q.id IS NOT DISTINCT FROM (SELECT default_quality_profile_id FROM user_settings WHERE user_id=$2)) DESC,
                        q.media_type NULLS LAST,q.created_at,q.id LIMIT 1))",
        )
        .bind(media)
        .bind(user.id)
        .fetch_one(&pool)
        .await
        .map_err(db)?
    } else {
        Value::Null
    };
    Ok(Json(json!({"items":items,"defaults":defaults})))
}
