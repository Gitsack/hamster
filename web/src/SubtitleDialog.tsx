import { useState, type FormEvent } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Captions, Check, Plus, Trash2 } from 'lucide-react'
import { canRetry } from './apiError'
import { Sheet } from './Sheet'
import {
  subtitleRequest,
  trackPath,
  useSubtitleOptions,
  useSubtitleTracks,
} from './subtitleQueries'
import {
  fullLanguages,
  languageName,
  matchText,
  missingLanguages,
  missingText,
  quotaText,
  type SubtitleAccount,
  type SubtitleOptions,
  type SubtitleQuota,
  type SubtitleResult,
  type SubtitleTrack,
} from './subtitleTracks'
import './subtitles.css'

type Search = { results: SubtitleResult[] }
const accountPath = '/api/v1/subtitles/account'

const sources = { embedded: 'In the file', sidecar: 'Next to the file', added: 'Added by you, only for you' }

function browserLanguage(languages: string[]) {
  const code = navigator.language.slice(0, 2).toLowerCase()
  return languages.includes(code) ? code : 'en'
}

/** The tracks of one file, and a search for more. */
export function SubtitleDialog({
  src,
  title,
  close,
  added,
}: {
  src: string
  title: string
  close: () => void
  added?: (track: string) => void
}) {
  const cache = useQueryClient()
  const options = useSubtitleOptions()
  const tracks = useSubtitleTracks(src)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const missing = tracks.data
    ? missingLanguages(options?.preferred ?? [], fullLanguages(tracks.data))
    : []
  const refresh = () => cache.invalidateQueries({ queryKey: ['subtitles'] })
  async function remove(track: SubtitleTrack) {
    setError('')
    setNotice('')
    try {
      await subtitleRequest(trackPath(src, track.id), { method: 'DELETE' })
      await Promise.all([refresh(), cache.invalidateQueries({ queryKey: ['subtitle-search', src] })])
      setNotice('Subtitles removed.')
    } catch (e) {
      setError((e as Error).message)
    }
  }
  return (
    // Keys typed here belong to the dialog, not to the player behind it.
    <div onKeyDown={(e) => e.stopPropagation()}>
      <Sheet title="Subtitles" close={close}>
        <div className="subtitle-dialog">
          <h3>{title}</h3>
          <section aria-label="Available subtitles">
            {tracks.isPending && <p role="status">Checking the file…</p>}
            {tracks.isError && <p role="alert">Could not read the subtitles of this file.</p>}
            {tracks.data?.length === 0 && <p>This file has no text subtitles.</p>}
            {!!missing.length && <p className="subtitle-missing">{missingText(missing)}</p>}
            <ul>
              {tracks.data?.map((track) => (
                <li key={track.id}>
                  <div>
                    <strong>{languageName(track.language)}</strong>
                    <small>
                      {[
                        sources[track.source],
                        track.forced && 'Forced',
                        track.hearingImpaired && 'Hearing impaired',
                      ]
                        .filter(Boolean)
                        .join(' · ')}
                    </small>
                    {track.label && <code>{track.label}</code>}
                  </div>
                  {track.source === 'added' && options?.writable && (
                    <button
                      className="icon"
                      title="Remove these subtitles"
                      aria-label={'Remove ' + languageName(track.language) + ' subtitles'}
                      onClick={() => void remove(track)}
                    >
                      <Trash2 />
                    </button>
                  )}
                </li>
              ))}
            </ul>
            {notice && <p role="status">{notice}</p>}
            {error && <p role="alert">{error}</p>}
          </section>
          {options?.canAdd ? (
            <FindSubtitles
              src={src}
              preferred={options.preferred}
              languages={options.languages}
              provider={options.provider!}
              added={async (track) => {
                setNotice('')
                await refresh()
                added?.(track)
              }}
            />
          ) : (
            options && (
              <p className="subtitle-hint">
                {options.canSetUp ? (
                  <>
                    To find subtitles online,{' '}
                    <a href="#/tools/playback">turn on Find subtitles in Settings</a>.
                  </>
                ) : options.provider && options.writable ? (
                  options.sharedDevice ? (
                    'This device uses a shared Hamster account. Sign in to Hamster to add subtitles.'
                  ) : (
                    'Only administrators can add subtitles on this server.'
                  )
                ) : (
                  'Subtitle files next to the video, such as Film.en.srt, appear here by themselves.'
                )}
              </p>
            )
          )}
        </div>
      </Sheet>
    </div>
  )
}

function FindSubtitles({
  src,
  preferred,
  languages,
  provider,
  added,
}: {
  src: string
  preferred: string[]
  languages: string[]
  provider: NonNullable<SubtitleOptions['provider']>
  added: (track: string) => Promise<void>
}) {
  const cache = useQueryClient()
  const [language, setLanguage] = useState(preferred.length ? '' : browserLanguage(languages))
  const [adding, setAdding] = useState('')
  const [error, setError] = useState('')
  // Chosen before signing in, and added right after it.
  const [chosen, setChosen] = useState<SubtitleResult>()
  const account = useQuery({
    queryKey: ['subtitle-account'],
    queryFn: ({ signal }) => subtitleRequest<SubtitleAccount>(accountPath, { signal }),
    retry: false,
    staleTime: 60000,
  })
  const setAccount = (data: SubtitleAccount) => cache.setQueryData(['subtitle-account'], data)
  const key = ['subtitle-search', src, language]
  const search = useQuery({
    queryKey: key,
    queryFn: ({ signal }) =>
      subtitleRequest<Search>(
        src + '/subtitles/search' + (language && '?language=' + encodeURIComponent(language)),
        { signal }
      ),
    retry: false,
    staleTime: 5 * 60000,
    refetchOnWindowFocus: false,
  })
  async function add(result: SubtitleResult) {
    setAdding(result.id)
    setError('')
    try {
      const reply = await subtitleRequest<{ track: string; quota: SubtitleQuota | null }>(
        src + '/subtitles/search',
        { body: { id: result.id } }
      )
      cache.setQueryData<Search>(
        key,
        (old) =>
          old && {
            results: old.results.map((r) =>
              r.id === result.id ? { ...r, track: reply.track } : r
            ),
          }
      )
      cache.setQueryData<SubtitleAccount>(
        ['subtitle-account'],
        (old) => old && { ...old, quota: reply.quota ?? old.quota }
      )
      await added(reply.track)
    } catch (e) {
      setError((e as Error).message)
      // The sign-in may have ended. Then the form comes back for the same result.
      const { data } = await account.refetch()
      if (data?.username === null) setChosen(result)
    } finally {
      setAdding('')
    }
  }
  const results = search.data?.results
  const username = account.data?.username
  const quota = quotaText(account.data?.quota)
  async function signOut() {
    setError('')
    try {
      await subtitleRequest(accountPath, { method: 'DELETE' })
      setAccount({ username: null, quota: null })
    } catch (e) {
      setError((e as Error).message)
    }
  }
  return (
    <section aria-label="Find subtitles">
      <div className="subtitle-search">
        <h3>Find subtitles</h3>
        <select
          aria-label="Search language"
          value={language}
          onChange={(e) => {
            setLanguage(e.target.value)
            setError('')
          }}
        >
          {preferred.length > 0 && (
            <option value="">{preferred.map(languageName).join(', ')}</option>
          )}
          {languages
            .map((code) => [languageName(code), code])
            .sort()
            .map(([name, code]) => (
              <option key={code} value={code}>
                {name}
              </option>
            ))}
        </select>
      </div>
      <p className="subtitle-source">
        Subtitles provided by{' '}
        <a href={provider.url} target="_blank" rel="noreferrer">
          {provider.name}
        </a>
      </p>
      {username && (
        <p className="subtitle-account">
          <span>
            Signed in as {username}
            {quota && ' · ' + quota}
          </span>
          <button onClick={() => void signOut()}>Sign out</button>
        </p>
      )}
      {search.isFetching && <p role="status">Searching…</p>}
      {error && <p role="alert">{error}</p>}
      {chosen && !username && (
        <ProviderSignIn
          provider={provider}
          close={() => {
            setChosen(undefined)
            setError('')
          }}
          done={(data) => {
            setAccount(data)
            setChosen(undefined)
            void add(chosen)
          }}
        />
      )}
      {search.isError && !search.isFetching && (
        <p role="alert">
          {search.error.message}
          {canRetry(search.error) && <button onClick={() => void search.refetch()}>Retry</button>}
        </p>
      )}
      {results?.length === 0 && <p>No subtitles found. Try another language.</p>}
      <ul>
        {results?.map((result) => (
          <li key={result.id}>
            <div>
              <strong>{languageName(result.language)}</strong>
              <small>
                <span data-match={result.match}>{matchText[result.match]}</span>
                {result.hearingImpaired && ' · Hearing impaired'}
                {result.forced && ' · Forced'}
                {result.translated && ' · Machine translated'}
              </small>
              {result.release && <code>{result.release}</code>}
            </div>
            {result.track ? (
              <span className="subtitle-added">
                <Check /> Added
              </span>
            ) : (
              <button
                disabled={!!adding || account.isPending}
                aria-label={
                  'Add ' + languageName(result.language) + ' subtitles ' + result.release
                }
                onClick={() => (username ? void add(result) : setChosen(result))}
              >
                <Plus /> {adding === result.id ? 'Adding…' : 'Add'}
              </button>
            )}
          </li>
        ))}
      </ul>
    </section>
  )
}

/** Members use their own account there. The server passes the password on and forgets it. */
function ProviderSignIn({
  provider,
  close,
  done,
}: {
  provider: NonNullable<SubtitleOptions['provider']>
  close: () => void
  done: (account: SubtitleAccount) => void
}) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  async function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    const form = new FormData(e.currentTarget)
    setBusy(true)
    setError('')
    try {
      done(
        await subtitleRequest<SubtitleAccount>(accountPath, {
          body: { username: form.get('username'), password: form.get('password') },
        })
      )
    } catch (e) {
      setError((e as Error).message)
      setBusy(false)
    }
  }
  return (
    <form
      className="subtitle-sign-in"
      aria-label={'Sign in to ' + provider.name}
      onSubmit={(e) => void submit(e)}
    >
      <p>
        Adding needs your own free account at{' '}
        <a href={provider.url} target="_blank" rel="noreferrer">
          {provider.name}
        </a>
        , not your Hamster password.
      </p>
      {/* Not "username" and "current-password": browsers would fill in the Hamster account. */}
      <label>
        Username, not the email address
        <input name="username" autoComplete="off" autoCapitalize="none" maxLength={255} required autoFocus />
      </label>
      <label>
        Password
        <input name="password" type="password" autoComplete="new-password" maxLength={255} required />
      </label>
      <p>Hamster does not store the password. You stay signed in for up to a day.</p>
      {error && <p role="alert">{error}</p>}
      <div>
        <button type="button" onClick={close}>
          Cancel
        </button>
        <button className="primary" disabled={busy}>
          {busy ? 'Signing in…' : 'Sign in and add'}
        </button>
      </div>
    </form>
  )
}

/** Opens the subtitles of a movie or episode. Amber when a preferred language is missing. */
export function SubtitlesButton({
  src,
  title,
  missing,
  wide,
}: {
  src: string
  title: string
  missing: string[]
  /** Show the text as well. */
  wide?: boolean
}) {
  const [open, setOpen] = useState(false)
  const text = missingText(missing)
  return (
    <>
      <button
        className={wide ? 'subtitles-button' : 'icon subtitles-button'}
        aria-haspopup="dialog"
        aria-label={'Subtitles for ' + title + (text && '. ' + text)}
        title={text || 'Subtitles'}
        data-missing={!!text || undefined}
        onClick={() => setOpen(true)}
      >
        <Captions />
        {wide && (text || 'Subtitles')}
      </button>
      {open && <SubtitleDialog src={src} title={title} close={() => setOpen(false)} />}
    </>
  )
}

function useMissing(src: string) {
  const { data } = useSubtitleTracks(src)
  const preferred = useSubtitleOptions()?.preferred ?? []
  return data ? missingLanguages(preferred, fullLanguages(data)) : []
}
/** Says which preferred languages a movie lacks, and opens its subtitles. */
export function MovieSubtitles({ src, title }: { src: string; title: string }) {
  return <SubtitlesButton wide src={src} title={title} missing={useMissing(src)} />
}
