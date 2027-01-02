//! An undone folder addition may have left the file of a listed movie behind. Such a movie
//! is added, but not requested: a list is no decision to download it a second time. If TMDB
//! has to tell which film it is and cannot be asked, it is left for the next sync. A movie that
//! a folder check linked may be in the library under another title. The list then adds nothing.
use super::*;
use hamster_discovery::{ListVideo, new_movies};
use hamster_imports::{Found, Sought, leftovers};

/// One answer per movie, or None if the library has it. This reads the disk and may ask TMDB, so no transaction is open.
pub(super) async fn look(pool: &PgPool, items: &[ListVideo]) -> Result<Vec<Option<Found>>, Error> {
    let new = new_movies(pool, items).await?;
    let sought: Vec<_> = new
        .iter()
        .map(|n| &items[*n])
        .map(|item| Sought {
            id: item.tmdb_id.as_deref(),
            imdb: item.imdb_id.as_deref(),
            title: Some(&item.title),
            year: item.year,
            ..Default::default()
        })
        .collect();
    let mut looks: Vec<_> = items.iter().map(|_| None).collect();
    for (n, found) in new
        .into_iter()
        .zip(leftovers(pool, "movie", &sought).await?)
    {
        looks[n] = Some(found);
    }
    Ok(looks)
}
