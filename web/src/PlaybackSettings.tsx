import { useState, type FormEvent } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import type { Api } from './api'
import { SubtitleProvider } from './SubtitleProvider'
import './playback-settings.css'

type Config = { transcoding: { encoderPreset: string; maxHeight: number; hlsEnabled: boolean } }
export default function PlaybackSettings({
  request,
  writable,
}: {
  request: Api
  writable: boolean
}) {
  const query = useQuery({
    queryKey: ['playback-settings'],
    queryFn: ({ signal }) => request<Config>('settings/playback', undefined, signal),
    staleTime: 0,
  })
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const settings = query.data?.transcoding
  async function run(test: boolean, e?: FormEvent<HTMLFormElement>) {
    e?.preventDefault()
    if (!writable || busy) return
    setBusy(true)
    setError('')
    setNotice('')
    try {
      if (test) {
        const result = await request<{ success: boolean }>('settings/playback/retest', {})
        if (!result.success)
          throw Error('FFmpeg could not encode the sample. Check the server installation.')
        setNotice('H.264 and AAC test encode passed.')
      } else if (e) {
        const form = new FormData(e.currentTarget)
        const transcoding = {
          encoderPreset: form.get('preset'),
          maxHeight: Number(form.get('height')),
          hlsEnabled: form.has('hls'),
        }
        await request('settings/playback', { transcoding }, undefined, 'PUT')
        await query.refetch()
        setNotice('Saved for new playback sessions.')
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Operation failed.')
    } finally {
      setBusy(false)
    }
  }
  return (
    <section className="playback-settings">
      <h2>Video playback</h2>
      <p>
        Server transcoding uses FFmpeg with H.264 video and stereo AAC. Direct playback leaves your
        files unchanged.
      </p>
      {query.isPending && <p role="status">Loading…</p>}
      {query.isError && <p role="alert">Playback settings unavailable.</p>}
      {settings && (
        <form key={JSON.stringify(settings)} onSubmit={(e) => run(false, e)}>
          <fieldset disabled={!writable || busy}>
            <label>
              Maximum resolution
              <select name="height" defaultValue={settings.maxHeight}>
                {[480, 720, 1080].map((h) => (
                  <option key={h} value={h}>
                    {h}p
                  </option>
                ))}
              </select>
            </label>
            <label>
              CPU preset
              <select name="preset" defaultValue={settings.encoderPreset}>
                <option value="fast">Fast · lower CPU usage</option>
                <option value="balanced">Balanced</option>
                <option value="quality">Quality · better compression</option>
              </select>
            </label>
            <label className="hls-enabled">
              <input name="hls" defaultChecked={settings.hlsEnabled} type="checkbox" />
              Use HLS on supported browsers
            </label>
          </fieldset>
          <p>
            When you choose Compatible quality, browsers with native HLS request six-second segments as you
            watch. Other browsers receive a continuous MP4 stream.
          </p>
          {writable && (
            <div>
              <button disabled={busy} type="button" onClick={() => run(true)}>
                Test encoder
              </button>
              <button disabled={busy} className="primary">
                Save settings
              </button>
            </div>
          )}
        </form>
      )}
      <CaptionSettings request={request} writable={writable} />
      <SubtitleProvider request={request} writable={writable} />
      {error && <p role="alert">{error}</p>}
      {(busy || notice) && <p role="status">{busy ? 'Working…' : notice}</p>}
    </section>
  )
}

function CaptionSettings({ request, writable }: { request: Api; writable: boolean }) {
  const [busy, setBusy] = useState(false)
  const [message, setMessage] = useState('')
  const cache = useQueryClient()
  const pruning = 'settings/subtitle-pruning'
  const extraction = 'settings/subtitle-extraction'
  const query = useQuery({
    queryKey: ['subtitle-settings'],
    queryFn: async ({ signal }) => {
      const [selection, fetching] = await Promise.all([
        request<{ options: { enabled: boolean; maxTracks: number; keepLanguages: string[] } }>(
          pruning,
          undefined,
          signal
        ),
        request<{ options: { enabled: boolean } }>(extraction, undefined, signal),
      ])
      return { ...selection.options, extract: fetching.options.enabled }
    },
  })
  if (query.isError) return <p role="alert">{query.error.message}</p>
  if (!query.data) return null
  async function save(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    const form = new FormData(e.currentTarget)
    setBusy(true)
    try {
      await request(
        pruning,
        {
          enabled: form.has('limit'),
          maxTracks: Number(form.get('max')),
          keepLanguages: String(form.get('languages'))
            .split(/[,\s]+/)
            .filter(Boolean),
        },
        undefined,
        'PUT'
      )
      await request(extraction, { enabled: form.has('extract') }, undefined, 'PUT')
      setMessage('Saved for new playback sessions.')
    } catch (err) {
      setMessage(err instanceof Error ? err.message : 'Save failed.')
    } finally {
      await query.refetch()
      void cache.invalidateQueries({ queryKey: ['subtitle-options'] })
      setBusy(false)
    }
  }
  return (
    <form key={JSON.stringify(query.data)} onSubmit={save}>
      <h2>Subtitles</h2>
      <p>
        The player offers text tracks inside a video and SRT, VTT, ASS or SSA files next to it. Limits
        apply to tracks inside the video and leave the original file intact.
      </p>
      <fieldset disabled={busy || !writable}>
        <label className="hls-enabled">
          <input name="extract" type="checkbox" defaultChecked={query.data.extract} />
          Offer embedded captions
        </label>
        <label className="hls-enabled">
          <input name="limit" type="checkbox" defaultChecked={query.data.enabled} />
          Limit visible tracks
        </label>
        <label>
          Maximum tracks
          <input
            type="number"
            min={1}
            max={100}
            name="max"
            required
            defaultValue={query.data.maxTracks}
          />
        </label>
        <label>
          Preferred languages
          <input
            name="languages"
            placeholder="de, en"
            defaultValue={query.data.keepLanguages.join(', ')}
          />
          <small>
            Language codes or English names. They come first in menus and searches, and titles without
            them are marked.
          </small>
        </label>
      </fieldset>
      {writable && (
        <div>
          <button disabled={busy}>Save subtitles</button>
        </div>
      )}
      {message && <p role="status">{message}</p>}
    </form>
  )
}
