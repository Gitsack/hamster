import { test } from '@japa/runner'
import { mkdtemp, mkdir, writeFile, rm, readFile } from 'node:fs/promises'
import path from 'node:path'
import { tmpdir } from 'node:os'
import { randomUUID } from 'node:crypto'
import AlbumsController from '#controllers/albums_controller'
import TracksController from '#controllers/tracks_controller'
import Artist from '#models/artist'
import Album from '#models/album'
import Track from '#models/track'
import Download from '#models/download'
import { indexerManager } from '#services/indexers/indexer_manager'
import { downloadManager } from '#services/download_clients/download_manager'
import { mediaInfoService } from '#services/media/media_info_service'
import { downloadImportService } from '#services/media/download_import_service'
import { RootFolderFactory } from '../../../database/factories/root_folder_factory.js'

test('a single targets only the selected track even when tagged as track one', async ({
  assert,
  cleanup,
}) => {
  const dir = await mkdtemp(path.join(tmpdir(), 'hamster-song-'))
  const folder = await RootFolderFactory.create({ path: path.join(dir, 'library') })
  const artist = await Artist.create({
    name: 'Song Test Artist',
    rootFolderId: folder.id,
    monitored: false,
    musicbrainzId: randomUUID(),
  })
  const album = await Album.create({
    artistId: artist.id,
    title: 'Song Test Album',
    requested: false,
    musicbrainzReleaseGroupId: randomUUID(),
  })
  const first = await Track.create({ albumId: album.id, title: 'Intro', trackNumber: 1 })
  const chosen = await Track.create({
    albumId: album.id,
    title: 'Glow',
    trackNumber: 7,
    musicbrainzId: randomUUID(),
  })
  const originalSearch = indexerManager.search
  const originalGrab = downloadManager.grab
  const originalInfo = mediaInfoService.getMediaInfo
  cleanup(async () => {
    indexerManager.search = originalSearch
    downloadManager.grab = originalGrab
    mediaInfoService.getMediaInfo = originalInfo
    await Download.query().where('albumId', album.id).delete()
    await album.delete()
    await artist.delete()
    await folder.delete()
    await rm(dir, { recursive: true, force: true })
  })
  const outputPath = path.join(dir, 'download')
  await mkdir(outputPath)
  await writeFile(path.join(outputPath, '01.flac'), 'requested audio')
  await writeFile(path.join(outputPath, '02.flac'), 'other audio')
  const release = {
    title: 'Song Test Artist - Glow (Single) FLAC',
    id: randomUUID(),
    size: 32000000,
    downloadUrl: 'https://example.invalid/single',
    indexer: 'fixture',
    source: 'direct',
    protocol: 'usenet',
  }
  let query: unknown
  indexerManager.search = async (options) => {
    query = options
    return {
      results: [{ ...release, title: 'Song Test Artist - Song Test Album FLAC' }, release],
    } as never
  }
  downloadManager.grab = async (request) =>
    Download.create({
      albumId: request.albumId,
      nzbInfo: { trackId: request.trackId },
      title: request.title,
      outputPath,
    })
  mediaInfoService.getMediaInfo = async (file) => ({
    title: file.endsWith('01.flac') ? 'Glow' : 'Intro',
    album: 'Glow - Single',
    trackNumber: 1,
    duration: 190,
    codec: 'flac',
    hasCover: false,
  })
  const controller = new AlbumsController()
  const response = {
    created: (data: unknown) => data,
    badRequest: (data: unknown) => data,
    notFound: (data: unknown) => data,
  }
  const result = (await controller.store({
    request: {
      validateUsing: async () => ({
        musicbrainzId: album.musicbrainzReleaseGroupId,
        song: { title: 'Glow', id: randomUUID() },
      }),
    },
    response,
  } as never)) as unknown as { id: string; title: string }
  assert.deepEqual(query, { artist: artist.name, track: chosen.title, limit: 25 })
  assert.equal(result.title, release.title)
  const download = await Download.findOrFail(result.id)
  assert.equal(download.nzbInfo.trackId, chosen.id)
  await album.refresh()
  assert.isFalse(album.requested)
  const imported = await downloadImportService.importDownload(download)
  assert.isTrue(imported.success, imported.errors.join(', '))
  assert.equal(imported.filesImported, 1)
  await first.refresh()
  await chosen.refresh()
  assert.isFalse(first.hasFile)
  assert.isTrue(chosen.hasFile)
  assert.equal(await readFile(path.join(outputPath, '02.flac'), 'utf8'), 'other audio')
  const files = (await new TracksController().files({
    response: { json: (data: unknown) => data },
  } as never)) as unknown as { id: string; title: string }[]
  assert.equal(files.find((f: { id: string }) => f.id === chosen.trackFileId)?.title, 'Glow')
})

test('malformed track IDs cannot fall back to an album search', async ({ assert, cleanup }) => {
  const artist = await Artist.create({ name: 'Song ID Test', monitored: false })
  const album = await Album.create({ artistId: artist.id, title: 'Validation' })
  cleanup(async () => {
    await album.delete()
    await artist.delete()
  })
  const result = (await new AlbumsController().searchAndDownload({
    params: { id: album.id },
    request: { qs: () => ({ trackId: 'wrong-id' }) },
    response: { badRequest: (data: unknown) => data },
  } as never)) as unknown as { error: string }
  assert.equal(result.error, 'Invalid track ID')
})
