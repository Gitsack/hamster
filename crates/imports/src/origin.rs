//! Keep the quality a film or episode was imported as, and which name said so.
//! The library file is renamed, so this is lost unless it is saved here.
use super::*;
use hamster_formats::{StatedQuality, stated_quality};

/// A release name that states its source wins, then a file name that does.
fn choose(
    release: Option<String>,
    file: Option<String>,
    media: &str,
) -> Option<(StatedQuality, Value)> {
    let read = |from: &'static str, name: Option<String>| {
        let name = name?;
        let quality = stated_quality(&name, media)?;
        let origin = json!({
            "from": from,
            "name": name,
            "source": quality.source,
            "resolution": quality.resolution,
        });
        Some((quality, origin))
    };
    let (release, file) = (read("release", release), read("file", file));
    if release.as_ref().is_none_or(|r| r.0.source.is_none())
        && file.as_ref().is_some_and(|f| f.0.source.is_some())
    {
        return file;
    }
    release.or(file)
}

pub(super) async fn record(
    conn: &mut PgConnection,
    plan: &Plan,
    file: Uuid,
    download: Option<Uuid>,
) -> Result<(), sqlx::Error> {
    if !matches!(plan.kind, Kind::Movie | Kind::Episode) {
        return Ok(());
    }
    let spec = plan.kind.spec();
    let release = if plan.link_in_place {
        None
    } else {
        // Season packs are one download for the show, with the file inside it.
        let owner = if plan.kind == Kind::Movie {
            "movie_id=$2"
        } else {
            "(episode_id=$2 OR (episode_id IS NULL AND tv_show_id=(SELECT tv_show_id FROM episodes WHERE id=$2)))"
        };
        sqlx::query_scalar::<_, String>(&format!(
            "SELECT title FROM downloads WHERE {owner} AND ($3::uuid IS NULL OR id=$3)
             AND (output_path=$1 OR starts_with($1,rtrim(output_path,'/')||'/'))
             ORDER BY created_at DESC,id LIMIT 1"
        ))
        .bind(plan.source.to_str())
        .bind(plan.target.0)
        .bind(download)
        .fetch_optional(&mut *conn)
        .await?
    };
    let name = plan
        .source
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_owned);
    if let Some((quality, origin)) = choose(release, name, spec.media) {
        sqlx::query(&format!(
            "UPDATE {}_files SET quality=$2,quality_origin=$3 WHERE id=$1",
            spec.file
        ))
        .bind(file)
        .bind(quality.text)
        .bind(origin)
        .execute(conn)
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prefers_the_name_that_states_a_source() {
        let pick = |release: &str, file: &str| {
            choose(Some(release.into()), Some(file.into()), "movies")
                .map(|(q, origin)| (q.text, origin["from"].as_str().unwrap().to_owned()))
        };
        let found = |text: &str, from: &str| Some((text.to_owned(), from.to_owned()));
        let web = "River.2022.1080p.WEB-DL.H.264-GRP";
        let bare = "River.2022.1080p.x264-GRP";
        assert_eq!(pick(web, "a1b2c3.mkv"), found("Web 1080p", "release"));
        assert_eq!(
            pick(web, "River.2022.720p.BluRay.mkv"),
            found("Web 1080p", "release")
        );
        assert_eq!(
            pick(bare, "River.2022.1080p.WEB-DL.mkv"),
            found("Web 1080p", "file")
        );
        assert_eq!(pick(bare, "a1b2c3.mkv"), found("1080p", "release"));
        assert_eq!(pick("River", "River.2022.720p.mkv"), found("720p", "file"));
        assert_eq!(pick("River", "River.2022.mkv"), None);
    }
}
