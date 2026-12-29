import { useState } from 'react'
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
  type SubtitleQuota,
  type SubtitleResult,
  type SubtitleTrack,
} from './subtitleTracks'
import './subtitles.css'

type Search = { results: SubtitleResult[]; quota: SubtitleQuota | null }

const sources = { embedded: 'In the file', sidecar: 'Next to the file', added: 'Added' }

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
                  {track.removable && options?.writable && (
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
                    <a href="#/tools/playback">set up a provider in Settings</a>.
                  </>
                ) : options.provider && options.writable ? (
                  'Only administrators can add subtitles on this server.'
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
  provider: string
  added: (track: string) => Promise<void>
}) {
  const cache = useQueryClient()
  const [language, setLanguage] = useState(preferred.length ? '' : browserLanguage(languages))
  const [adding, setAdding] = useState('')
  const [error, setError] = useState('')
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
            quota: reply.quota ?? old.quota,
            results: old.results.map((r) =>
              r.id === result.id ? { ...r, track: reply.track } : r
            ),
          }
      )
      await added(reply.track)
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setAdding('')
    }
  }
  const results = search.data?.results
  const quota = quotaText(search.data?.quota)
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
        {provider}
        {quota && ' · ' + quota}
      </p>
      {search.isFetching && <p role="status">Searching {provider}…</p>}
      {error && <p role="alert">{error}</p>}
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
              </small>
              {result.release && <code>{result.release}</code>}
            </div>
            {result.track ? (
              <span className="subtitle-added">
                <Check /> Added
              </span>
            ) : (
              <button
                disabled={!!adding}
                aria-label={
                  'Add ' + languageName(result.language) + ' subtitles ' + result.release
                }
                onClick={() => void add(result)}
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

/** Opens the subtitles of a movie or episode. Amber when a preferred language is missing. */
export function SubtitlesButton({
  src,
  title,
  missing,
}: {
  src: string
  title: string
  missing: string[]
}) {
  const [open, setOpen] = useState(false)
  const text = missingText(missing)
  return (
    <>
      <button
        className="icon subtitles-button"
        aria-haspopup="dialog"
        aria-label={'Subtitles for ' + title + (text && '. ' + text)}
        title={text || 'Subtitles'}
        data-missing={!!text || undefined}
        onClick={() => setOpen(true)}
      >
        <Captions />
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
export function MovieSubtitles({ src, title }: { src: string; title: string }) {
  return <SubtitlesButton src={src} title={title} missing={useMissing(src)} />
}
/** Says which preferred languages a movie lacks. */
export function MissingSubtitles({ src }: { src: string }) {
  const text = missingText(useMissing(src))
  return text ? (
    <p className="subtitle-missing">
      <Captions aria-hidden="true" />
      {text}
    </p>
  ) : null
}
