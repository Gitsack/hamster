//! List the issues of a comic, manga or magazine series that indexers offer.
//! Magazines have no metadata provider, so releases double as their catalog.
use super::*;
use axum::extract::Path;
use hamster_titles::{Identity, Issue, Series};
use provider::Categories;
use std::collections::BTreeMap;

pub(super) fn router() -> Router<PgPool> {
    Router::new().route("/authors/{id}/issues/available", get(available))
}

pub(super) fn category(kind: Series) -> Categories {
    Categories::Only(if kind == Series::Magazine { 7010 } else { 7030 })
}

async fn available(
    Extension(user): Extension<User>,
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, Error> {
    if !user.is_admin {
        return Err(error(StatusCode::FORBIDDEN, "Administrator required"));
    }
    let _slot = SEARCHES
        .try_acquire()
        .map_err(|_| error(StatusCode::TOO_MANY_REQUESTS, "Search busy"))?;
    let (name, kind) =
        sqlx::query_as::<_, (String, String)>("SELECT name,kind FROM authors WHERE id=$1")
            .bind(id)
            .fetch_optional(&pool)
            .await
            .map_err(db)?
            .and_then(|(name, kind)| Some((name, Series::parse(&kind)?)))
            .ok_or_else(|| error(StatusCode::NOT_FOUND, "Series not found"))?;
    let owned = sqlx::query_scalar::<_, String>(
        "SELECT issue FROM books WHERE author_id=$1 AND issue IS NOT NULL",
    )
    .bind(id)
    .fetch_all(&pool)
    .await
    .map_err(db)?
    .iter()
    .filter_map(|raw| Issue::parse(kind, raw))
    .map(|series| Identity::Issue {
        series,
        title: name.clone(),
    })
    .collect::<Vec<_>>();
    let sources = provider::sources(&pool).await?;
    let count = sources.len();
    let groups = query_sources(sources, vec![name.clone()], category(kind)).await?;
    let mut skipped = Vec::new();
    let mut found = BTreeMap::<Issue, usize>::new();
    for (_, _, source, hits) in groups {
        let Ok(hits) = hits else {
            skipped.push(source);
            continue;
        };
        for hit in hits {
            if let Some(issue) = Issue::find(kind, &name, &hit.title)
                && !owned.iter().any(|item| item.matches(&hit.title))
            {
                *found.entry(issue).or_default() += 1;
            }
        }
    }
    let issues = found
        .iter()
        .rev()
        .take(200)
        .map(|(issue, releases)| {
            json!({"issue":issue.to_string(),"title":issue.title(&name),"releases":releases})
        })
        .collect::<Vec<_>>();
    Ok(Json(
        json!({"issues":issues,"sources":count,"skippedIndexers":skipped}),
    ))
}
