import { DateTime } from 'luxon'
import { BaseModel, belongsTo, column } from '@adonisjs/lucid/orm'
import type { BelongsTo } from '@adonisjs/lucid/types/relations'
import DownloadClient from './download_client.js'
import Album from './album.js'
import Release from './release.js'
import Indexer from './indexer.js'
import Movie from './movie.js'
import TvShow from './tv_show.js'
import Episode from './episode.js'
import Book from './book.js'
import type { MediaType } from './app_setting.js'

export type DownloadStatus =
  | 'queued'
  | 'downloading'
  | 'paused'
  | 'completed'
  | 'failed'
  | 'importing'

export interface NzbInfo {
  /** Restrict import to this song even if the release contains other audio. */
  trackId?: string
  guid?: string
  title?: string
  downloadUrl?: string
  size?: number
  indexer?: string
  replaceExisting?: boolean
  /**
   * How many times automatic recovery has re-driven this download through the
   * import pipeline. Persisted here rather than in a column so the retry ceiling
   * survives a restart without a schema change.
   */
  importRetries?: number
}

export default class Download extends BaseModel {
  @column({ isPrimary: true })
  declare id: string

  @column()
  declare downloadClientId: string | null

  @column()
  declare externalId: string | null

  @column()
  declare title: string

  @column()
  declare status: DownloadStatus

  // decimal(5,2): pg hands it back as a string ("61.00"), which progress bars
  // treat as no value and draw full
  @column({ consume: (value: string | number | null) => (value === null ? 0 : Number(value)) })
  declare progress: number

  @column()
  declare sizeBytes: number | null

  @column()
  declare remainingBytes: number | null

  @column()
  declare etaSeconds: number | null

  @column()
  declare mediaType: MediaType | null

  @column()
  declare albumId: string | null

  @column()
  declare releaseId: string | null

  @column()
  declare movieId: string | null

  @column()
  declare tvShowId: string | null

  @column()
  declare episodeId: string | null

  @column()
  declare bookId: string | null

  @column()
  declare indexerId: string | null

  @column()
  declare nzbInfo: NzbInfo

  @column()
  declare outputPath: string | null

  @column()
  declare errorMessage: string | null

  @column.dateTime()
  declare startedAt: DateTime | null

  @column.dateTime()
  declare completedAt: DateTime | null

  @column.dateTime({ autoCreate: true })
  declare createdAt: DateTime

  @column.dateTime({ autoCreate: true, autoUpdate: true })
  declare updatedAt: DateTime | null

  @belongsTo(() => DownloadClient)
  declare downloadClient: BelongsTo<typeof DownloadClient>

  @belongsTo(() => Album)
  declare album: BelongsTo<typeof Album>

  @belongsTo(() => Release)
  declare release: BelongsTo<typeof Release>

  @belongsTo(() => Indexer)
  declare indexer: BelongsTo<typeof Indexer>

  @belongsTo(() => Movie)
  declare movie: BelongsTo<typeof Movie>

  @belongsTo(() => TvShow)
  declare tvShow: BelongsTo<typeof TvShow>

  @belongsTo(() => Episode)
  declare episode: BelongsTo<typeof Episode>

  @belongsTo(() => Book)
  declare book: BelongsTo<typeof Book>
}
