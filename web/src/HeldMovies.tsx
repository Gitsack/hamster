import { FolderSearch } from 'lucide-react'
import type { Leftover } from './LeftoverSheet'

/** A movie that a list added without requesting it, because an undo may have left its file. */
export type Held = Pick<Leftover, 'state' | 'folders' | 'unsure'> & { id: string; title: string }

const reasons = {
  present: 'Hamster just found the file from before the undo.',
  changed: 'There is still a file in its place, but it changed since the undo.',
  unknown: 'The file was not found, and the storage may be disconnected.',
}

/** Shown once, with the result of the sync that added them. */
export function HeldMovies({ movies }: { movies: Held[] }) {
  const folders = [...new Map(movies.flatMap((m) => m.folders).map((f) => [f.id, f])).values()]
  const states = (['present', 'changed', 'unknown'] as const).filter((state) =>
    movies.some((movie) => movie.state === state)
  )
  const one = movies.length === 1
  const offline = states.includes('unknown')
  return (
    <section className="il-held" aria-label="Added without requesting a download">
      <h3>
        {one ? '1 movie was' : movies.length.toLocaleString() + ' movies were'} added, but not
        requested
      </h3>
      <p>
        {one ? 'Its file was' : 'Their files were'} linked from a folder, and that was undone.
        Hamster does not download {one ? 'it' : 'them'} again unless you ask for it.
      </p>
      {states.map((state) => (
        <div key={state}>
          <p>{reasons[state]}</p>
          <ul>
            {movies
              .filter((movie) => movie.state === state)
              .map((movie) => (
                <li key={movie.id}>
                  <a href={'#/movies/' + movie.id}>{movie.title}</a>
                  {movie.unsure && (
                    <small> Only title and year match, so it could be another film.</small>
                  )}
                </li>
              ))}
          </ul>
        </div>
      ))}
      <p>
        <strong>To use what you have,</strong> check the folder and confirm the match there. Nothing
        is linked before that.
      </p>
      <p>
        <strong>To download instead,</strong> open the movie and choose{' '}
        <b>More actions → Request for library</b>.
        {offline &&
          ' If the storage was disconnected, reconnect it and check the folder first. If the file is gone, request the movie the same way. Syncing the list again does not request it.'}
      </p>
      <div className="il-actions">
        {folders.map((folder) => (
          <button
            key={folder.id}
            onClick={() => {
              location.hash = '#/tools/imports/library?folder=' + folder.id
            }}
          >
            <FolderSearch />
            Check {folder.name}
          </button>
        ))}
      </div>
    </section>
  )
}
