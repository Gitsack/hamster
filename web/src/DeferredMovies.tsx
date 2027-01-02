export type Deferred = { title: string; year: number | null }

/** Shown with the result of a sync that could not ask TMDB which films these are. */
export function DeferredMovies({
  movies,
  reason,
  csv,
}: {
  movies: Deferred[]
  reason?: string | null
  /** The list came from a file that was chosen on this page. */
  csv?: boolean
}) {
  const one = movies.length === 1
  return (
    <section className="il-held" aria-label="Left for the next sync">
      <h3>
        {one ? '1 movie was' : movies.length.toLocaleString() + ' movies were'} left for the next
        sync
      </h3>
      <p>
        Nothing was added, requested or downloaded for {one ? 'it' : 'them'}. A movie from about the
        same year is in your library without an IMDb ID, or its file may still be in your folder
        after an undo. TMDB could not say whether it is {one ? 'this one' : 'one of these'}.
      </p>
      {reason && <p>The lookup failed with: {reason}</p>}
      <ul>
        {movies.map((movie, n) => (
          <li key={n}>
            {movie.title}
            {movie.year ? ` (${movie.year})` : ''}
          </li>
        ))}
      </ul>
      <p>
        <strong>To add {one ? 'it' : 'them'},</strong> choose <b>Sync list</b> again once TMDB can
        be reached. Lists never sync on their own.
        {csv && ' If you reload this page first, choose the CSV file again.'} If it keeps failing,
        check the TMDB key in <a href="#/tools/media">Settings → Media → Libraries</a>. Everything
        else on the list was synced as usual.
      </p>
    </section>
  )
}
