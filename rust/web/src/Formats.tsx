import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Plus, Pencil, Trash2, Check, X, FlaskConical } from 'lucide-react'
import type { Api } from './api'
import './formats.css'

type Props = { request: Api; writable: boolean }
type Profile = { id: string; name: string; mediaType: string | null }
const rules = {
  contains: ['Contains', 'Pattern or text'],
  notContains: ['Excludes', 'Pattern or text'],
  resolution: ['Resolution', '2160p, 1080p, 720p, 480p'],
  source: ['Source', 'web, bluray, dvd, remux, hdtv, cam'],
  codec: ['Codec', 'x264, x265, av1, vp9, xvid, divx'],
  language: ['Language', 'de, en, fr, multi…'],
  releaseGroup: ['Release group', 'Group name or pattern'],
}
type Rule = {
  name: string
  implementation: keyof typeof rules
  value: string
  negate: boolean
  required: boolean
}
type Format = {
  id: string
  name: string
  includeWhenRenaming: boolean
  specifications: Rule[]
  qualityProfiles: { id: string; name: string; score: number }[]
}
type Verdict = {
  accepted: boolean
  score: number
  rejections: string[]
  customFormatScore: number
  quality: {
    name: string | null
    codec: string | null
    hdr: string | null
    audioCodec: string | null
    languages: string[]
  }
}
type Match = { id: string; matches: boolean }
const blank = (): Rule => ({
  name: '',
  implementation: 'contains',
  value: '',
  negate: false,
  required: true,
})
const signed = (n: number) => (n > 0 ? '+' + n : String(n))
function Editor({
  initial,
  close,
  save,
  busy,
  error,
}: {
  initial: Format
  close: () => void
  save: (format: Format) => void
  busy: boolean
  error: string
}) {
  const [draft, set] = useState(initial)
  const specs = draft.specifications
  const change = (i: number, patch: Partial<Rule>) =>
    set({ ...draft, specifications: specs.map((s, k) => (k === i ? { ...s, ...patch } : s)) })
  return (
    <form
      className="cf-editor"
      onSubmit={(e) => {
        e.preventDefault()
        save(draft)
      }}
    >
      <h2>{draft.id ? 'Edit format' : 'New format'}</h2>
      <label>
        Format name
        <input
          required
          autoFocus
          maxLength={255}
          value={draft.name}
          onChange={(e) => set({ ...draft, name: e.target.value })}
          placeholder="German surround sound"
        />
      </label>
      <p>Every required rule must pass. If you add optional rules, at least one must pass too.</p>
      {specs.map((rule, i) => (
        <fieldset key={i}>
          <legend>Rule {i + 1}</legend>
          <div className="cf-row">
            <label>
              Label
              <input
                required
                maxLength={255}
                value={rule.name}
                onChange={(e) => change(i, { name: e.target.value })}
              />
            </label>
            <label>
              Match
              <select
                value={rule.implementation}
                onChange={(e) =>
                  change(i, { implementation: e.target.value as Rule['implementation'], value: '' })
                }
              >
                {Object.entries(rules).map(([key, [name]]) => (
                  <option key={key} value={key}>
                    {name}
                  </option>
                ))}
              </select>
            </label>
            <label>
              Value
              <input
                required
                value={rule.value}
                maxLength={1024}
                onChange={(e) => change(i, { value: e.target.value })}
                placeholder={rules[rule.implementation]?.[1]}
              />
            </label>
          </div>
          <div className="cf-row">
            <label>
              <input
                type="checkbox"
                checked={rule.required}
                onChange={(e) => change(i, { required: e.target.checked })}
              />
              Required
            </label>
            <label>
              <input
                type="checkbox"
                checked={rule.negate}
                onChange={(e) => change(i, { negate: e.target.checked })}
              />
              Invert
            </label>
            {specs.length > 1 && (
              <button
                type="button"
                className="icon"
                aria-label={'Remove rule ' + (i + 1)}
                onClick={() => set({ ...draft, specifications: specs.filter((_, k) => k !== i) })}
              >
                <Trash2 />
              </button>
            )}
          </div>
          <small>
            {['contains', 'notContains', 'releaseGroup'].includes(rule.implementation)
              ? 'Case-insensitive Rust regex. Unsupported patterns match as literal text.'
              : rules[rule.implementation]?.[1]}
          </small>
        </fieldset>
      ))}
      <div className="cf-row">
        <button
          type="button"
          disabled={specs.length >= 64}
          onClick={() => set({ ...draft, specifications: [...specs, blank()] })}
        >
          <Plus />
          Add rule
        </button>
        <label>
          <input
            type="checkbox"
            checked={draft.includeWhenRenaming}
            onChange={(e) => set({ ...draft, includeWhenRenaming: e.target.checked })}
          />
          Include when renaming
        </label>
      </div>
      {error && <p role="alert">{error}</p>}
      <div className="cf-row">
        <button disabled={busy} className="primary">
          Save format
        </button>
        <button type="button" disabled={busy} onClick={close}>
          Cancel
        </button>
      </div>
    </form>
  )
}

export default function Formats({ request, writable }: Props) {
  const formats = useQuery({
    queryKey: ['admin', 'customformats'],
    queryFn: ({ signal }) => request<Format[]>('customformats', undefined, signal),
  })
  const profiles = useQuery({
    queryKey: ['admin', 'qualityprofiles'],
    queryFn: ({ signal }) => request<Profile[]>('qualityprofiles', undefined, signal),
  })
  const [editing, edit] = useState<Format>()
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const [selected, select] = useState('')
  const [title, type] = useState('')
  const [results, setResults] = useState<{ matches: Match[]; verdict?: Verdict }>()
  const profile = profiles.data?.find((p) => p.id === selected)
  const verdict = results?.verdict
  async function run(work: () => Promise<void>) {
    setBusy(true)
    setError('')
    setResults(undefined)
    try {
      await work()
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Request failed')
    } finally {
      setBusy(false)
    }
  }
  function write(path: string, method: string, body?: object) {
    return run(async () => {
      await request(path, body, undefined, method)
      edit(undefined)
      await formats.refetch()
    })
  }
  function test() {
    return run(async () => {
      const [matches, verdict] = await Promise.all([
        request<Match[]>('customformats/test', { releaseTitle: title }),
        profile
          ? request<Verdict>('qualityprofiles/' + profile.id + '/test', { title })
          : undefined,
      ])
      setResults({ matches, verdict })
    })
  }
  if (formats.error || profiles.error)
    return <p role="alert">{(formats.error || profiles.error)?.message}</p>
  if (!formats.data || !profiles.data) return <p>Loading rules…</p>
  if (editing)
    return (
      <Editor
        initial={editing}
        close={() => {
          edit(undefined)
          setError('')
        }}
        save={(f) => write('customformats' + (f.id ? '/' + f.id : ''), f.id ? 'PUT' : 'POST', f)}
        busy={busy}
        error={error}
      />
    )
  return (
    <section className="cf-home">
      <div className="cf-row">
        <h2>Custom formats</h2>
        {writable && (
          <button
            disabled={busy}
            onClick={() =>
              edit({
                id: '',
                name: '',
                includeWhenRenaming: false,
                specifications: [blank()],
                qualityProfiles: [],
              })
            }
          >
            <Plus />
            New format
          </button>
        )}
      </div>
      <form
        className="cf-preview"
        onSubmit={(e) => {
          e.preventDefault()
          test()
        }}
      >
        <div className="cf-row">
          <label>
            Quality profile
            <select
              value={profile?.id ?? ''}
              disabled={busy}
              onChange={(e) => {
                select(e.target.value)
                setResults(undefined)
              }}
            >
              <option value="">All formats</option>
              {profiles.data.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                  {p.mediaType ? ' · ' + p.mediaType : ''}
                </option>
              ))}
            </select>
          </label>
          <label>
            Release title
            <input
              required
              maxLength={4096}
              disabled={busy}
              placeholder="Film.2026.1080p.WEB.x265-GROUP"
              value={title}
              onChange={(e) => {
                type(e.target.value)
                setResults(undefined)
              }}
            />
          </label>
          <button disabled={busy || !title.trim()} className="primary">
            <FlaskConical />
            Test
          </button>
        </div>
        {results ? (
          <div role="status">
            {verdict ? (
              <>
                <strong className={verdict.accepted ? 'cf-pass' : 'cf-fail'}>
                  {verdict.accepted ? 'Accepted' : 'Rejected'}
                </strong>{' '}
                · {verdict.score} points · {signed(verdict.customFormatScore)} from formats
                <p>
                  {[
                    verdict.quality.name || 'Unknown quality',
                    verdict.quality.codec,
                    verdict.quality.hdr,
                    verdict.quality.audioCodec,
                    ...verdict.quality.languages,
                  ]
                    .filter(Boolean)
                    .join(' · ')}
                </p>
                {verdict.rejections.map((reason) => (
                  <div key={reason} className="cf-fail">
                    {reason}
                  </div>
                ))}
              </>
            ) : (
              <strong>
                {results.matches.filter((m) => m.matches).length} of {results.matches.length}{' '}
                formats match
              </strong>
            )}
          </div>
        ) : (
          <p>
            {profile
              ? 'Assigned scores affect this profile. Test a release to preview its ranking.'
              : 'Select a profile to inspect scores or test a title against all formats.'}
          </p>
        )}
      </form>
      {error && <p role="alert">{error}</p>}
      {!formats.data.length && <p>No custom formats yet.</p>}
      {formats.data.map((f) => {
        const score = f.qualityProfiles.find((p) => p.id === profile?.id)?.score
        const path = 'customformats/' + f.id
        const matched = results?.matches.find((m) => m.id === f.id)?.matches
        return (
          <article className="cf-row" key={f.id}>
            <div>
              <strong>{f.name}</strong>{' '}
              {matched !== undefined && (
                <small className={matched ? 'cf-pass' : ''}>{matched ? 'Match' : 'No match'}</small>
              )}
              <p>
                {f.specifications
                  .map(
                    (s) =>
                      (s.negate ? '¬ ' : '') +
                      (rules[s.implementation]?.[0] ?? s.implementation) +
                      ' ' +
                      s.value +
                      (s.required ? '' : ' (optional)')
                  )
                  .join(' · ')}
              </p>
              {!profile && f.qualityProfiles.length > 0 && (
                <small>
                  {f.qualityProfiles.map((p) => p.name + ' ' + signed(p.score)).join(' · ')}
                </small>
              )}
            </div>
            {profile &&
              (writable ? (
                <form
                  className="cf-row"
                  key={profile.id + '-' + score}
                  onSubmit={(e) => {
                    e.preventDefault()
                    write(path + '/profile', 'POST', {
                      qualityProfileId: profile.id,
                      score: Number(new FormData(e.currentTarget).get('score')),
                    })
                  }}
                >
                  <input
                    aria-label={'Score for ' + f.name}
                    type="number"
                    required
                    name="score"
                    min={-2147483648}
                    max={2147483647}
                    defaultValue={score}
                    placeholder="Score"
                  />
                  <button
                    className="icon"
                    disabled={busy}
                    aria-label={'Save score for ' + f.name}
                    title="Save score"
                  >
                    <Check />
                  </button>
                  {score !== undefined && (
                    <button
                      type="button"
                      disabled={busy}
                      className="icon"
                      aria-label={'Unassign ' + f.name}
                      title="Unassign"
                      onClick={() => write(path + '/profile/' + profile.id, 'DELETE')}
                    >
                      <X />
                    </button>
                  )}
                </form>
              ) : (
                <span>{score === undefined ? 'Unassigned' : signed(score)}</span>
              ))}
            {writable && (
              <div className="cf-row">
                <button
                  disabled={busy}
                  className="icon"
                  aria-label={'Edit ' + f.name}
                  onClick={() => {
                    setError('')
                    edit(f)
                  }}
                >
                  <Pencil />
                </button>
                <button
                  disabled={busy}
                  className="icon"
                  aria-label={'Delete ' + f.name}
                  onClick={() => {
                    if (confirm('Delete ' + f.name + ' and all its profile scores?'))
                      write(path, 'DELETE')
                  }}
                >
                  <Trash2 />
                </button>
              </div>
            )}
          </article>
        )
      })}
    </section>
  )
}
