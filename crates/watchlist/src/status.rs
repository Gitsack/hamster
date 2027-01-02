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

/// Key, entry, files on disk, files expected, wanted, transfer, the member's own request, and
/// when an unreleased film is due.
type Row = (
    String,
    Option<Uuid>,
    i32,
    i32,
    bool,
    Option<Uuid>,
    Option<String>,
    Option<Value>,
);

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
    let rows = sqlx::query_as::<_, Row>(include_str!("status.sql"))
        .bind(section)
        .bind(&ids)
        .bind(user.id)
        .bind(user.is_admin)
        .fetch_all(&pool)
        .await
        .map_err(db)?;
    let mut items = serde_json::Map::new();
    for (key, id, files, total, wanted, download, request, upcoming) in rows {
        if id.is_none() && !wanted && request.is_none() {
            continue;
        }
        // Members can only follow a transfer they asked for.
        let transfer = download.filter(|_| user.is_admin || request.is_some());
        let mut item = json!({"status":label(files,total,wanted,download.is_some()),"libraryId":id,
                "downloadId":transfer,"files":files,"total":total});
        // Beside the status, which still says whether the film was asked for.
        if let Some(due) = upcoming {
            item["upcoming"] = due;
        }
        if !user.is_admin {
            item["request"] = json!(request);
        }
        items.insert(key, item);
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
