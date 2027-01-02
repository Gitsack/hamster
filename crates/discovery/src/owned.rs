//! A title added because its file is already in the library. Saved without a request
//! and unfollowed in one transaction, so automation never sees it as wanted.
use super::*;

pub struct OwnedTitle {
    addition: Addition,
    groups: Vec<Group>,
}

impl OwnedTitle {
    /// Look up what the title needs. Nothing is written yet.
    pub async fn prepare(
        pool: &PgPool,
        media: &str,
        data: Metadata,
        root_folder_id: Uuid,
        requester: Uuid,
    ) -> Result<Self, Error> {
        let kind = match media {
            "movies" => Movies,
            "books" => Books,
            "music" => Albums,
            _ => return Err(bad("Add this title to your library first.")),
        };
        let mut addition = Addition {
            kind,
            root_folder_id,
            quality_profile_id: None,
            data,
            entries: Vec::new(),
            number: None,
            fetch_tracks: kind == Albums,
            requester: Some(requester),
            defaulted: false,
        };
        let groups = prepare(pool, &mut addition)
            .await
            .map_err(|(code, Json(mut body))| {
                // There is no lookup option to untick here.
                if let Some(text) = body["error"].as_str() {
                    body["error"] =
                        json!(text.trim_end_matches(" Untick automatic lookup to continue."));
                }
                (code, Json(body))
            })?;
        Ok(Self { addition, groups })
    }

    /// A movie or show whose details were looked up earlier. Needs no provider, so a
    /// long folder can be added while TMDB is away.
    pub fn stored(
        media: &str,
        mut data: Metadata,
        guide: Option<ShowGuide>,
        root_folder_id: Uuid,
        requester: Option<Uuid>,
    ) -> Result<Self, Error> {
        let kind = match (media, &guide) {
            ("movies", None) => Movies,
            ("tv", Some(_)) => Tvshows,
            _ => return Err(bad("Look this title up again.")),
        };
        let groups = guide.map_or_else(Vec::new, |guide| {
            data.show = Some(guide.details);
            guide.seasons
        });
        let mut addition = Addition {
            kind,
            root_folder_id,
            quality_profile_id: None,
            data,
            entries: Vec::new(),
            number: None,
            fetch_tracks: false,
            requester,
            defaulted: false,
        };
        addition.validate()?;
        Ok(Self { addition, groups })
    }

    /// Disc, number and title of every track of an album.
    pub fn tracks(&self) -> impl Iterator<Item = (i32, i32, &str)> {
        self.groups.iter().flat_map(|disc| {
            disc.entries
                .iter()
                .map(|(number, title)| (disc.number, *number, title.as_str()))
        })
    }

    /// Fails with a conflict, changing nothing, if the library already has the title.
    pub async fn insert(&mut self, conn: &mut sqlx::PgConnection) -> Result<Uuid, Error> {
        let id = store::insert(conn, &mut self.addition, &self.groups).await?;
        collection::leave_alone(conn, self.addition.kind, id).await?;
        Ok(id)
    }
}

/// Every season and episode of a show, kept until the show is added.
#[derive(Serialize, Deserialize)]
pub struct ShowGuide {
    seasons: Vec<Group>,
    details: show::Details,
}

impl ShowGuide {
    pub async fn fetch(pool: &PgPool, id: &str) -> Result<Self, Error> {
        if !id.parse::<u32>().is_ok_and(|n| n > 0) {
            return Err(bad("Invalid provider identifier."));
        }
        let (seasons, raw) = providers::seasons(pool, id).await?;
        Ok(Self {
            seasons,
            details: show::Details::parse(&raw),
        })
    }

    /// Season, episode and title.
    pub fn episodes(&self) -> impl Iterator<Item = (i32, i32, &str)> {
        self.seasons.iter().flat_map(|season| {
            season
                .entries
                .iter()
                .map(|(number, title)| (season.number, *number, title.as_str()))
        })
    }
}

fn video(media: &str) -> Result<Kind, Error> {
    match media {
        "movies" => Ok(Movies),
        "tv" => Ok(Tvshows),
        _ => Err(bad("Invalid media type")),
    }
}

/// Movies or shows on TMDB. Only the title and year are sent.
pub async fn video_search(
    pool: &PgPool,
    media: &str,
    title: &str,
    year: Option<i32>,
) -> Result<Vec<Metadata>, Error> {
    let title: String = title.chars().take(200).collect();
    providers::search_year(pool, video(media)?, &title, year).await
}

/// None if TMDB has no entry with this number.
pub async fn video_by_id(pool: &PgPool, media: &str, id: u32) -> Result<Option<Metadata>, Error> {
    match providers::title(pool, video(media)?, id).await {
        Err((StatusCode::NOT_FOUND, _)) => Ok(None),
        found => found,
    }
}
