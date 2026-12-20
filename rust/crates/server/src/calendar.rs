use axum::{
    Json, Router,
    extract::{Query, State},
    http::{StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use chrono::{Duration, NaiveDate, Utc};
use serde::Deserialize;
use serde_json::Value;
use sqlx::PgPool;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Range {
    start: Option<NaiveDate>,
    end: Option<NaiveDate>,
    past_days: Option<u16>,
    future_days: Option<u16>,
    unmonitored: Option<bool>,
}
pub fn router() -> Router<PgPool> {
    Router::new()
        .route("/calendar", get(index))
        .route("/calendar.ics", get(export))
}
async fn events(pool: PgPool, range: Range) -> Result<Vec<Value>, StatusCode> {
    let today = Utc::now().date_naive();
    let start = range
        .start
        .unwrap_or(today - Duration::days(range.past_days.unwrap_or(7).into()));
    let end = range
        .end
        .unwrap_or(today + Duration::days(range.future_days.unwrap_or(30).into()));
    if end < start || (end - start).num_days() > 730 {
        return Err(StatusCode::BAD_REQUEST);
    }
    sqlx::query_scalar(include_str!("calendar.sql"))
        .bind(start)
        .bind(end)
        .bind(range.unmonitored.unwrap_or(false))
        .fetch_all(&pool)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}
async fn index(
    State(pool): State<PgPool>,
    Query(range): Query<Range>,
) -> Result<Json<Vec<Value>>, StatusCode> {
    events(pool, range).await.map(Json)
}
fn line(output: &mut String, key: &str, text: &str) {
    let escaped = text
        .replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace('\r', "")
        .replace('\n', "\\n");
    output.push_str(key);
    output.push(':');
    let mut n = key.len() + 1;
    for c in escaped.chars() {
        if n + c.len_utf8() > 75 {
            output.push_str("\r\n ");
            n = 1;
        }
        output.push(c);
        n += c.len_utf8();
    }
    output.push_str("\r\n");
}
async fn export(
    State(pool): State<PgPool>,
    Query(range): Query<Range>,
) -> Result<impl IntoResponse, StatusCode> {
    let mut out =
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Hamster//Media Calendar//EN\r\n".to_owned();
    let stamp = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    for e in events(pool, range).await? {
        out.push_str("BEGIN:VEVENT\r\n");
        line(&mut out, "UID", e["uid"].as_str().unwrap_or_default());
        line(&mut out, "DTSTAMP", &stamp);
        line(
            &mut out,
            "DTSTART;VALUE=DATE",
            &e["startDate"].as_str().unwrap_or_default().replace('-', ""),
        );
        line(&mut out, "SUMMARY", e["title"].as_str().unwrap_or_default());
        if let Some(desc) = e["description"].as_str() {
            line(&mut out, "DESCRIPTION", desc);
        }
        out.push_str("END:VEVENT\r\n");
    }
    out.push_str("END:VCALENDAR\r\n");
    Ok((
        [
            (header::CONTENT_TYPE, "text/calendar; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=hamster.ics",
            ),
        ],
        out,
    ))
}
#[test]
fn folds_unicode_and_escapes_text() {
    let mut text = String::new();
    line(
        &mut text,
        "SUMMARY",
        &format!("{}\r\nEND:VEVENT,;", "猫".repeat(50)),
    );
    assert!(text.split("\r\n").all(|l| l.len() <= 75));
    assert!(
        text.replace("\r\n ", "")
            .ends_with("\\nEND:VEVENT\\,\\;\r\n")
    );
}
