//! User-visible request and monitoring flags. Keep the allowed columns explicit.
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{post, put},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Clone, Copy)]
enum Kind {
    Movie,
    Show,
    Book,
    Album,
    Artist,
    Author,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Flags {
    requested: Option<bool>,
    monitored: Option<bool>,
}

pub fn router() -> Router<PgPool> {
    let mut routes = Router::new();
    for (name, kind) in [
        ("movies", Kind::Movie),
        ("tvshows", Kind::Show),
        ("books", Kind::Book),
        ("albums", Kind::Album),
        ("artists", Kind::Artist),
        ("authors", Kind::Author),
    ] {
        routes = routes.route(
            &format!("/{name}/{{id}}"),
            put(
                move |State(pool): State<PgPool>,
                      Path(id): Path<Uuid>,
                      Json(flags): Json<Flags>| update(pool, id, kind, flags),
            ),
        );
    }
    for (name, kind) in [("movies", Kind::Movie), ("books", Kind::Book)] {
        routes = routes.route(
            &format!("/{name}/{{id}}/request"),
            post(
                move |State(pool): State<PgPool>,
                      Path(id): Path<Uuid>,
                      Json(flags): Json<Flags>| {
                    update(
                        pool,
                        id,
                        kind,
                        Flags {
                            requested: Some(flags.requested.unwrap_or(true)),
                            monitored: None,
                        },
                    )
                },
            ),
        );
    }
    routes
}

async fn update(
    pool: PgPool,
    id: Uuid,
    kind: Kind,
    flags: Flags,
) -> Result<Json<Value>, StatusCode> {
    let table = match kind {
        Kind::Movie => "movies",
        Kind::Show => "tv_shows",
        Kind::Book => "books",
        Kind::Album => "albums",
        Kind::Artist => "artists",
        Kind::Author => "authors",
    };
    let (column, value) = match (flags.requested, flags.monitored) {
        (Some(v), None) if !matches!(kind, Kind::Artist | Kind::Author) => ("requested", v),
        (None, Some(v)) if !matches!(kind, Kind::Album | Kind::Book) => ("monitored", v),
        _ => return Err(StatusCode::UNPROCESSABLE_ENTITY),
    };
    let extra = if column == "monitored" && matches!(kind, Kind::Artist | Kind::Author) {
        ", monitored_at=CASE WHEN $1 THEN COALESCE(monitored_at,now()) ELSE NULL END"
    } else {
        ""
    };
    // Identifiers above are constants. Never interpolate a supplied path or field.
    let result = sqlx::query(&format!(
        "UPDATE {table} SET {column}=$1,updated_at=now(){extra} WHERE id=$2"
    ))
    .bind(value)
    .bind(id)
    .execute(&pool)
    .await
    .map_err(|err| {
        tracing::error!(%err,"flag update failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    if result.rows_affected() == 0 {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(Json(json!({"id":id,(column):value})))
}
