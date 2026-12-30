//! An undone folder addition may have left the file of a listed movie behind. Such a movie
//! is added, but not requested: a list is no decision to download it a second time.
use super::*;
use hamster_discovery::{ListVideo, new_movies};
use hamster_imports::{Leftover, Sought, leftovers};

pub(super) struct Look {
    /// Asked from TMDB if the list has only an IMDb ID.
    pub tmdb: Option<String>,
    /// None if nothing is left of it, so it is requested as usual.
    pub left: Option<Leftover>,
}

/// One answer per movie, or None if the library has it. This reads the disk and may ask TMDB, so no transaction is open.
pub(super) async fn look(pool: &PgPool, items: &[ListVideo]) -> Result<Vec<Option<Look>>, Error> {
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
    for (n, (tmdb, left)) in new
        .into_iter()
        .zip(leftovers(pool, "movie", &sought).await?)
    {
        looks[n] = Some(Look { tmdb, left });
    }
    Ok(looks)
}
