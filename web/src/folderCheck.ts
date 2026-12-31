/** The review of a whole library folder, as the server sends it. See crates/imports/src/folder. */
export type Option = {
  title: string
  year?: number | null
  providerId?: string | null
  image?: string | null
  overview?: string | null
  /** The administrator said that it is this movie of the library. */
  sameAs?: string
}
/** A movie of the library that is known only by its IMDb ID. */
export type Listed = {
  id: string
  title: string
  year: number | null
  requested: boolean
  downloading: boolean
  /** Its library folder, if it is another one. */
  elsewhere: string | null
  hasFile?: boolean
}
export type CheckTitle = {
  id: string
  section: 'movies' | 'tvshows'
  name: string
  year: number | null
  state: 'clear' | 'chosen' | 'choice' | 'waiting' | 'out'
  reason: string | null
  error: string | null
  options: Option[]
  choice: Option | null
  libraryId: string | null
  /** What the library calls it. */
  libraryTitle?: string | null
  /** How many movies of `listed` may be the same film. */
  near?: number
  /** TMDB did not answer when it was asked for the IMDb ID. */
  lookAgain?: boolean
  /** The movie that an administrator said this is, while TMDB confirmed another film. */
  conflict?: string | null
  /** Season, episode and title. */
  guide: [number, number, string][]
}
export type CheckFile = {
  id: string
  titleId: string | null
  path: string
  size: number
  season: number | null
  episodes: number[]
  episodeTitle: string | null
  fixed: boolean
  state: 'ready' | 'choice' | 'out' | 'queued' | 'added' | 'failed' | 'undone'
  reason: string | null
  detail: string | null
  /** Files with the same target exclude each other. */
  target: string | null
  selectable: boolean
  selected: boolean
}
export type Totals = Record<
  | 'files'
  | 'selected'
  | 'movies'
  | 'episodes'
  | 'newMovies'
  | 'newShows'
  | 'filled'
  | 'requested'
  | 'downloading'
  | 'upgrades'
  | 'open',
  number
>
export type Change = {
  titles: CheckTitle[]
  files: CheckFile[]
  totals: Totals
  listed?: Listed[]
  revision: string
}
export type Summary = {
  id: string
  root: string
  path: string
  phase: 'scanning' | 'matching' | 'review' | 'adding' | 'added' | 'undoing'
  registered: number
  skipped: number
  partial: boolean
  error: string | null
  interrupted: boolean
  /** The storage of the folder went away. */
  offline: boolean
  /** The last undo. What is still added was used or changed before it. */
  undoneAt: string | null
  /** An undo stopped, and an older build did not save what it was confirmed for. */
  unconfirmed?: boolean
}
export type Check = Summary &
  Partial<Change> & {
    lookup?: boolean
    /** No file of this folder is registered, so Hamster cannot tell if it is mounted. */
    unproven?: boolean
    progress?: {
      files: number
      titles: number
      lookedUp: number
      queued: number
      done: number
      added: number
      failed: number
    }
  }
/** `asked` keeps answered questions in their place until the page is opened again. */
export type Review = Check & Change & { asked: Set<string> }

export const resolved = (title?: CheckTitle) =>
  title?.state === 'clear' || title?.state === 'chosen'

export function openReview(check: Check, before?: Review): Review {
  const review = check as Check & Change
  const asked = new Set(before?.id === check.id ? before.asked : [])
  const titles = new Map(review.titles.map((title) => [title.id, title]))
  for (const title of review.titles) if (!resolved(title)) asked.add(title.id)
  for (const file of review.files)
    if (file.state === 'choice' && resolved(titles.get(file.titleId ?? ''))) asked.add(file.id)
  return { ...review, asked }
}

function replace<T extends { id: string }>(list: T[], changed: T[]) {
  const next = new Map(changed.map((item) => [item.id, item]))
  return list.map((item) => next.get(item.id) ?? item)
}

export function applyChange(review: Review, change: Change): Review {
  return openReview(
    {
      ...review,
      ...change,
      titles: replace(review.titles, change.titles),
      files: replace(review.files, change.files),
    },
    review
  )
}

/** What one click shows at once. The answer of the server replaces it. */
export function tick(review: Review, ids: string[], selected: boolean): Review {
  const list = new Set(ids)
  return {
    ...review,
    files: review.files.map((file) =>
      list.has(file.id) && file.selectable ? { ...file, selected } : file
    ),
  }
}

export type Question = { key: string; title: CheckTitle; files: CheckFile[] }
export type Sorted = {
  /** Movies and shows without a certain match, with their files. */
  titles: Question[]
  /** Files that need a decision: one, or several for the same movie or episode. */
  files: Question[]
  /** Movies that may be in the library under another title. */
  maybe: Question[]
  movies: Question[]
  shows: Question[]
  out: CheckFile[]
}

export function sorted(review: Review): Sorted {
  const titles = new Map(review.titles.map((title) => [title.id, title]))
  const found: Sorted = { titles: [], files: [], maybe: [], movies: [], shows: [], out: [] }
  const groups = new Map<string, Question>()
  const add = (list: Question[], key: string, title: CheckTitle, file: CheckFile) => {
    const known = groups.get(key)
    if (known) {
      // Files of one film can have titles of their own. The disputed one needs the answer.
      if (title.conflict) known.title = title
      return known.files.push(file)
    }
    const question = { key, title, files: [file] }
    groups.set(key, question)
    list.push(question)
  }
  for (const file of review.files) {
    const title = titles.get(file.titleId ?? '')
    // Said to be a movie that has its file. The answer stays in its place, like any other.
    const full = saidFull(file, title) && review.asked.has(file.id)
    if ((file.state === 'out' && !full) || !title) {
      found.out.push(file)
      continue
    }
    const askedTitle = review.asked.has(title.id)
    if (askedTitle && !full) add(found.titles, 'title/' + title.id, title, file)
    if (!resolved(title)) continue
    if (review.asked.has(file.id)) {
      const list = title.near || title.choice?.sameAs ? found.maybe : found.files
      add(list, 'file/' + (file.target ?? file.id), title, file)
    } else if (title.section === 'tvshows') add(found.shows, 'show/' + title.id, title, file)
    // The answered question already shows this movie.
    else if (!askedTitle) add(found.movies, 'movie/' + file.id, title, file)
  }
  const name = (question: Question) =>
    (question.title.choice?.title ?? question.title.name).toLowerCase()
  for (const list of [found.titles, found.movies, found.shows])
    list.sort((a, b) => name(a).localeCompare(name(b)))
  const place = ({ files: [file] }: Question) =>
    (file.season ?? 1e4) * 1e5 + (file.episodes[0] ?? 0)
  const disputed = ({ title }: Question) => Number(!!title.conflict)
  for (const list of [found.files, found.maybe])
    list.sort(
      (a, b) => disputed(b) - disputed(a) || name(a).localeCompare(name(b)) || place(a) - place(b)
    )
  return found
}

/** The movies that a match may be, by the rule of the server: from about the same year. */
export function nearby(title: CheckTitle, listed: Listed[] = []) {
  const year = title.choice?.year
  return title.near
    ? listed.filter((movie) => !year || !movie.year || Math.abs(movie.year - year) <= 1)
    : []
}

/** The administrator said that it is a movie which already has a file. */
export const saidFull = (file: CheckFile, title?: CheckTitle) =>
  file.reason === 'has_file' && !!title?.choice?.sameAs

/** Matches without an answer that hinge on a missing IMDb ID. */
export function doubtful(review: Review) {
  const { files, maybe } = sorted(review)
  const open = ({ files }: Question) => !files.some((file) => file.selected)
  const near = maybe.filter((question) => question.title.near && open(question))
  const wanted = (movie: Listed) => (movie.requested && !movie.hasFile) || movie.downloading
  const entries = ({ title }: Question) =>
    (review.listed ?? []).filter((movie) => movie.id === title.libraryId && wanted(movie))
  const named = files.filter(
    (question) =>
      question.files[0].reason?.startsWith('imdb_') &&
      open(question) &&
      (question.title.lookAgain || entries(question).length)
  )
  const all = [...near, ...named]
  const movies = new Set([
    ...near.flatMap(({ title }) => nearby(title, review.listed)).filter(wanted),
    ...named.flatMap(entries),
  ])
  return {
    /** Those that may be in the library under another title. */
    near: near.length,
    all: all.length,
    /** For how many TMDB may still say it. */
    again: all.filter(({ title }) => title.lookAgain).length,
    /** Movies that can still download although their file may be here. */
    wanted: [...movies],
    /** How many of all have the title and year of one of those. */
    named: named.filter((question) => entries(question).length).length,
  }
}

const two = (n: number) => String(n).padStart(2, '0')
export const seasonName = (season: number | null) =>
  season == null ? 'No season' : season ? 'Season ' + season : 'Specials'

/** `S01E02`, `S02E01–E02` or nothing. */
export function episodeCode(file: Pick<CheckFile, 'season' | 'episodes'>) {
  if (file.season == null || !file.episodes.length) return ''
  const { episodes } = file
  const run = episodes.every((n, i) => !i || n === episodes[i - 1] + 1)
  const list = run && episodes.length > 1 ? [episodes[0], episodes.at(-1)!] : episodes
  return 'S' + two(file.season) + list.map((n) => 'E' + two(n)).join(run ? '–' : '+')
}

export function count(n: number, one: string, many = one + 's') {
  return n.toLocaleString() + ' ' + (n === 1 ? one : many)
}

/** Why a title has no certain match. */
export function titleReason(title: CheckTitle) {
  const kind = title.section === 'movies' ? 'movie' : 'show'
  const texts: Record<string, string> = {
    several: `More than one ${kind} has this name and year.`,
    no_year: 'The name has no year, so this is only a guess.',
    year_differs: `TMDB knows this ${kind} only with another year.`,
    name_differs: 'Nothing on TMDB has exactly this name.',
    no_match: `TMDB knows no ${kind} with this name.`,
    unnamed: `The file does not say which ${kind} it is.`,
    no_key: 'Not in your library, and Hamster has no TMDB key to look it up.',
    no_guide: 'The list of episodes is missing. Choose the show again to load it.',
    left_out: 'Left out.',
  }
  return texts[title.reason ?? ''] ?? title.error ?? 'Not looked up yet.'
}

const sameName =
  'Your library has a movie with this title and year, but knows it only by its IMDb ID. The IMDb ID of this match is missing, so it could be a different film. If they are the same, select the file. If you are not sure, leave it out and check the folder again later.'

const maybeListed = (title?: CheckTitle) =>
  'It may be in your library under another title. ' +
  (title?.lookAgain
    ? 'TMDB did not tell its IMDb ID, so Hamster cannot tell.'
    : 'TMDB does not know its IMDb ID, so Hamster cannot tell. Checking again will not change that.')

/** Why a file of a matched title is not selected by itself. */
export function fileReason(file: CheckFile, title?: CheckTitle) {
  const texts: Record<string, string> = {
    duplicate: 'More than one file for this title. Choose one.',
    imdb_entry: sameName,
    imdb_duplicate: sameName,
    maybe_listed: maybeListed(title),
    maybe_listed_duplicate: maybeListed(title),
    several_episodes:
      'This file holds more than one episode. Hamster links a file to one episode. Choose which, or leave it out.',
    no_number: 'The name has no episode number.',
    not_in_guide: 'The show has no such episode.',
    guessed_number: 'The number comes from the folder and the start of the name.',
    upgrades:
      'Followed with automatic upgrades on. Once added, Hamster may download a better release.',
    downloading: 'A download for it is already running and will go on.',
  }
  return texts[file.reason ?? ''] ?? ''
}

export const outReasons: Record<string, string> = {
  has_file: 'Already has a file in your library',
  same_file: 'The same file under another name',
  other_folder: 'The title belongs to another library folder',
  wrong_type: 'Not for this type of folder',
  settling: 'Changed a moment ago and may still be copied. Check again later',
}

/** Why undo leaves a title alone. Never says who, nor what exactly someone did in private. */
export const stayReasons: Record<string, string> = {
  used: 'someone played, watched or saved it',
  tagged: 'tagged',
  reported: 'has a problem report',
  followed: 'follow setting changed',
  requested: 'requested',
  unrequested: 'request cancelled',
  download: 'has a download',
  version: 'has another version',
  other_file: 'has another file',
  file_changed: 'file moved or replaced',
  edited: 'edited',
  removed: 'already removed',
  moving: 'being moved',
}
