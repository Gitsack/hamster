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
