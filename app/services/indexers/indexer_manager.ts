import { foldAccents, splitElisions } from '#utils/release_match'
import Indexer from '#models/indexer'
import ProwlarrConfig from '#models/prowlarr_config'
import {
  newznabService,
  RateLimitError,
  type NewznabSearchResult,
  type NewznabIndexerConfig,
} from './newznab_service.js'
import { prowlarrService, type ProwlarrSearchResult } from './prowlarr_service.js'

/**
 * Clean a title for use as a search query by removing special characters
 * that can interfere with indexer text search (e.g. apostrophes, asterisks).
 */
function sanitizeSearchQuery(title: string): string {
  return splitElisions(foldAccents(title))
    .replace(/[^a-zA-Z0-9\s-]/g, '')
    .replace(/\s+/g, ' ')
    .trim()
}

export type MediaType = 'movie' | 'tv' | 'music' | 'book' | 'app' | 'other'

export interface UnifiedSearchResult {
  id: string
  title: string
  indexer: string
  indexerId: string
  size: number
  publishDate: string
  downloadUrl: string
  infoUrl?: string
  grabs?: number
  seeders?: number
  peers?: number
  protocol: 'usenet' | 'torrent'
  source: 'direct' | 'prowlarr'
  category?: string
  categoryId?: number
  mediaType?: MediaType
  // Music-specific
  artist?: string
  album?: string
  year?: number
  quality?: string
}

/**
 * Derive a broad media type from a Newznab category ID.
 * Newznab category ranges: 2000s=Movies, 3000s=Audio/Music, 4000s=PC/Apps,
 * 5000s=TV, 7000s=Books, 8000s=Other (8010=Audiobook)
 */
export function classifyMediaType(categoryId: number | undefined): MediaType | undefined {
  if (categoryId === undefined) return undefined
  const major = Math.floor(categoryId / 1000)
  switch (major) {
    case 2:
      return 'movie'
    case 3:
      return 'music'
    case 4:
      return 'app'
    case 5:
      return 'tv'
    case 7:
      return 'book'
    case 8:
      return 'book'
    default:
      return 'other'
  }
}

export interface SkippedIndexer {
  indexerId: string
  reason: 'rate_limited'
  availableAt: number | null
}

export interface SearchResult {
  results: UnifiedSearchResult[]
  skippedIndexers: SkippedIndexer[]
}

export interface SearchOptions {
  query?: string
  artist?: string
  album?: string
  track?: string
  year?: number
  indexerIds?: string[]
  useProwlarr?: boolean
  limit?: number
  // If true, use general search without music-specific filters
  generalSearch?: boolean
  // If true, skip deduplication
  skipDedup?: boolean
}

export interface MovieSearchOptions {
  title: string
  year?: number
  imdbId?: string
  tmdbId?: string
  alternateTitles?: string[]
  indexerIds?: string[]
  limit?: number
}

export interface TvSearchOptions {
  title: string
  season?: number
  episode?: number
  year?: number
  tvdbId?: string
  imdbId?: string
  alternateTitles?: string[]
  airDate?: string
  seriesType?: 'standard' | 'daily' | 'anime'
  indexerIds?: string[]
  limit?: number
}

export interface BookSearchOptions {
  title: string
  author?: string
  indexerIds?: string[]
  limit?: number
}

export class IndexerManager {
  // Track rate-limited indexers with cooldown timestamps (5 minute cooldown)
  private rateLimitCooldowns = new Map<string, number>()
  private static RATE_LIMIT_COOLDOWN_MS = 5 * 60 * 1000

  /**
   * Check if an indexer is currently in rate limit cooldown
   */
  private isIndexerRateLimited(indexerId: string): boolean {
    const cooldownUntil = this.rateLimitCooldowns.get(indexerId)
    if (!cooldownUntil) return false
    if (Date.now() >= cooldownUntil) {
      this.rateLimitCooldowns.delete(indexerId)
      return false
    }
    return true
  }

  /**
   * Mark an indexer as rate-limited with cooldown
   */
  private markIndexerRateLimited(indexerId: string): void {
    this.rateLimitCooldowns.set(indexerId, Date.now() + IndexerManager.RATE_LIMIT_COOLDOWN_MS)
  }

  /**
   * Return the current set of rate-limited indexers with their cooldown timestamps.
   */
  public getRateLimitedIndexers(): Array<{ indexerId: string; availableAt: number }> {
    const now = Date.now()
    return Array.from(this.rateLimitCooldowns.entries())
      .filter(([_, cooldownUntil]) => cooldownUntil > now)
      .map(([indexerId, cooldownUntil]) => ({ indexerId, availableAt: cooldownUntil }))
  }

  /**
   * Search across all configured indexers
   */
  async search(options: SearchOptions): Promise<SearchResult> {
    const results: UnifiedSearchResult[] = []
    const skippedDueToRateLimit: string[] = []

    // Get Prowlarr config if enabled
    const prowlarrConfig = await ProwlarrConfig.query().where('syncEnabled', true).first()

    // Get direct indexers
    const directIndexers = await Indexer.query()
      .where('enabled', true)
      .if(options.indexerIds?.length, (query) => {
        query.whereIn('id', options.indexerIds!)
      })

    // Search via Prowlarr if configured and not filtered to specific indexers
    if (prowlarrConfig && options.useProwlarr !== false) {
      try {
        const config = { url: prowlarrConfig.baseUrl, apiKey: prowlarrConfig.apiKey }
        const prowlarrResults =
          options.generalSearch || options.track
            ? // General search without music-specific filters, same as direct indexers
              await prowlarrService.search(config, {
                query: [options.artist, options.album, options.track, options.query]
                  .filter(Boolean)
                  .join(' '),
                limit: options.limit,
              })
            : await prowlarrService.searchMusic(config, {
                query: options.query,
                artist: options.artist,
                album: options.album,
                limit: options.limit,
              })

        results.push(...this.mapProwlarrResults(prowlarrResults))
      } catch (error) {
        console.error('Prowlarr search failed:', error)
      }
    }

    // Search direct indexers in parallel (skip rate-limited ones)
    const directSearches = directIndexers.map(async (indexer) => {
      if (this.isIndexerRateLimited(indexer.id)) {
        skippedDueToRateLimit.push(indexer.id)
        return []
      }

      try {
        const config: NewznabIndexerConfig = {
          id: indexer.id,
          name: indexer.name,
          url: indexer.settings.baseUrl || '',
          apiKey: indexer.settings.apiKey || '',
          categories: indexer.settings.categories || [],
          enabled: indexer.enabled,
        }

        let searchResults: NewznabSearchResult[]
        const query = [options.artist, options.album, options.track, options.query]
          .filter(Boolean)
          .join(' ')

        if (options.generalSearch) {
          // General search without music-specific filters (like Prowlarr)
          searchResults = await newznabService.search(config, query, {
            limit: options.limit,
            categories: [], // No category filter
          })
        } else if (options.track) {
          // Track-specific search - use general search with track title
          // This might find singles, EPs, or compilations containing the track
          searchResults = await newznabService.search(config, query, {
            limit: options.limit,
          })
        } else {
          // Try music search first, fallback to general search
          try {
            searchResults = await newznabService.searchMusic(config, {
              query: options.query,
              artist: options.artist,
              album: options.album,
              year: options.year,
              limit: options.limit,
            })
          } catch {
            // Fallback to general search if music search fails
            searchResults = await newznabService.search(config, query, {
              limit: options.limit,
            })
          }
        }

        return this.mapNewznabResults(searchResults)
      } catch (error) {
        console.error(`Search failed for indexer ${indexer.name}:`, error)
        return []
      }
    })

    const directResults = await Promise.all(directSearches)
    results.push(...directResults.flat())

    // Sort by publish date (newest first)
    results.sort((a, b) => {
      const dateA = new Date(a.publishDate).getTime()
      const dateB = new Date(b.publishDate).getTime()
      return dateB - dateA
    })

    const skippedIndexers = skippedDueToRateLimit.map((id) => ({
      indexerId: id,
      reason: 'rate_limited' as const,
      availableAt: this.rateLimitCooldowns.get(id) || null,
    }))

    // Deduplicate by title (prefer larger files) - skip if requested
    if (options.skipDedup) {
      return { results, skippedIndexers }
    }

    const seen = new Map<string, UnifiedSearchResult>()
    for (const result of results) {
      const key = result.title.toLowerCase()
      const existing = seen.get(key)
      if (!existing || result.size > existing.size) {
        seen.set(key, result)
      }
    }

    return { results: Array.from(seen.values()), skippedIndexers }
  }

  /**
   * Get download URL for a search result
   */
  async getDownloadUrl(result: UnifiedSearchResult): Promise<string> {
    if (result.source === 'prowlarr') {
      const prowlarrConfig = await ProwlarrConfig.query().where('syncEnabled', true).first()
      if (!prowlarrConfig) {
        throw new Error('Prowlarr is not configured')
      }

      return prowlarrService.getDownloadUrl(
        { url: prowlarrConfig.baseUrl, apiKey: prowlarrConfig.apiKey },
        result.id,
        result.indexerId
      )
    }

    // For direct indexers, the downloadUrl is already set
    return result.downloadUrl
  }

  /**
   * Test an indexer connection
   */
  async testIndexer(
    url: string,
    apiKey: string
  ): Promise<{ success: boolean; error?: string; categories?: number[] }> {
    try {
      const capabilities = await newznabService.getCapabilities(url, apiKey)

      // Get music category IDs
      const musicCategories = capabilities.categories
        .filter((cat) => cat.id >= 3000 && cat.id < 4000)
        .flatMap((cat) => [cat.id, ...(cat.subCategories?.map((sub) => sub.id) || [])])

      // Also verify search works (caps endpoint often works without proper auth)
      try {
        await newznabService.search(
          {
            id: 'test',
            name: 'Test',
            url,
            apiKey,
            categories: [],
            enabled: true,
          },
          'test',
          { limit: 1 }
        )
      } catch (searchError) {
        // If search fails with auth error, report it
        const message = searchError instanceof Error ? searchError.message : 'Search failed'
        if (
          message.toLowerCase().includes('credentials') ||
          message.toLowerCase().includes('auth')
        ) {
          return {
            success: false,
            error: `Capabilities OK but search failed: ${message}`,
          }
        }
        // Other search errors (no results, etc.) are OK for test
      }

      return {
        success: true,
        categories: musicCategories,
      }
    } catch (error) {
      return {
        success: false,
        error: error instanceof Error ? error.message : 'Connection failed',
      }
    }
  }

  private mapNewznabResults(results: NewznabSearchResult[]): UnifiedSearchResult[] {
    return results.map((result) => ({
      id: result.guid,
      title: result.title,
      indexer: result.indexer,
      indexerId: result.indexerId,
      size: result.size,
      publishDate: result.pubDate,
      downloadUrl: result.downloadUrl,
      infoUrl: result.infoUrl,
      grabs: result.grabs,
      seeders: result.seeders,
      peers: result.peers,
      protocol: 'usenet' as const,
      source: 'direct' as const,
      category: result.category,
      categoryId: result.categoryId,
      mediaType: classifyMediaType(result.categoryId),
      artist: result.artist,
      album: result.album,
      year: result.year,
      quality: this.detectQuality(result.title),
    }))
  }

  private mapProwlarrResults(results: ProwlarrSearchResult[]): UnifiedSearchResult[] {
    return results.map((result) => {
      const primaryCat = result.categories?.[0]
      return {
        id: result.guid,
        title: result.title,
        indexer: result.indexer,
        indexerId: String(result.indexerId),
        size: result.size,
        publishDate: result.publishDate,
        downloadUrl: result.downloadUrl,
        infoUrl: result.infoUrl,
        grabs: result.grabs,
        seeders: result.seeders,
        peers: result.leechers,
        protocol: result.protocol,
        source: 'prowlarr' as const,
        category: primaryCat?.name,
        categoryId: primaryCat?.id,
        mediaType: classifyMediaType(primaryCat?.id),
        artist: result.artist,
        album: result.album,
        year: result.year,
        quality: this.detectQuality(result.title),
      }
    })
  }

  private detectQuality(title: string): string | undefined {
    const lowerTitle = title.toLowerCase()

    if (lowerTitle.includes('flac') || lowerTitle.includes('lossless')) {
      if (
        lowerTitle.includes('24bit') ||
        lowerTitle.includes('24-bit') ||
        lowerTitle.includes('hi-res')
      ) {
        return 'FLAC 24bit'
      }
      return 'FLAC'
    }

    if (lowerTitle.includes('alac')) return 'ALAC'
    if (lowerTitle.includes('wav')) return 'WAV'
    if (lowerTitle.includes('320')) return 'MP3 320'
    if (lowerTitle.includes('v0')) return 'MP3 V0'
    if (lowerTitle.includes('256')) return 'MP3 256'
    if (lowerTitle.includes('192')) return 'MP3 192'
    if (lowerTitle.includes('aac')) return 'AAC'
    if (lowerTitle.includes('ogg')) return 'OGG Vorbis'
    if (lowerTitle.includes('mp3')) return 'MP3'

    return undefined
  }

  private detectVideoQuality(title: string): string | undefined {
    const lowerTitle = title.toLowerCase()

    if (lowerTitle.includes('2160p') || lowerTitle.includes('4k') || lowerTitle.includes('uhd'))
      return '2160p'
    if (lowerTitle.includes('1080p')) return '1080p'
    if (lowerTitle.includes('720p')) return '720p'
    if (lowerTitle.includes('480p') || lowerTitle.includes('sd')) return '480p'
    if (lowerTitle.includes('bluray') || lowerTitle.includes('blu-ray')) return 'BluRay'
    if (lowerTitle.includes('remux')) return 'Remux'
    if (lowerTitle.includes('web-dl') || lowerTitle.includes('webdl')) return 'WEB-DL'
    if (lowerTitle.includes('webrip')) return 'WEBRip'
    if (lowerTitle.includes('hdtv')) return 'HDTV'

    return undefined
  }

  /**
   * Search for movies across Prowlarr and direct indexers.
   * Supports alternate titles (e.g. original language title) — if the primary
   * title returns no results from direct indexers, each alternate title is tried.
   */
  async searchMovies(options: MovieSearchOptions): Promise<UnifiedSearchResult[]> {
    const allTitles = [options.title, ...(options.alternateTitles || [])]
    const allResults: UnifiedSearchResult[] = []

    let isFirstTitle = true
    for (const title of allTitles) {
      const titleResults = await this._searchMoviesSingleTitle(
        { ...options, title },
        !isFirstTitle // skip Prowlarr for alternate titles (it uses IDs internally)
      )
      allResults.push(...titleResults)
      isFirstTitle = false
    }

    // Deduplicate by downloadUrl
    const seen = new Map<string, UnifiedSearchResult>()
    for (const result of allResults) {
      const key = result.downloadUrl
      if (!seen.has(key)) {
        seen.set(key, result)
      }
    }

    const deduped = Array.from(seen.values())

    if (deduped.length === 0) {
      const prowlarrConfig = await ProwlarrConfig.query().where('syncEnabled', true).first()
      const directIndexers = await Indexer.query().where('enabled', true)
      if (!prowlarrConfig && directIndexers.length === 0) {
        throw new Error(
          'No indexers configured. Please configure Prowlarr or add indexers in settings.'
        )
      }
    }

    // Sort by size (larger = better quality usually)
    return deduped.sort((a, b) => b.size - a.size)
  }

  private async _searchMoviesSingleTitle(
    options: MovieSearchOptions,
    skipProwlarr: boolean
  ): Promise<UnifiedSearchResult[]> {
    const results: UnifiedSearchResult[] = []

    // Movie categories: 2000 (Movies), 2010 (Foreign), 2020 (Other), 2030 (SD), 2040 (HD), 2045 (UHD), 2050 (BluRay), 2060 (3D)
    const movieCategories = [2000, 2010, 2020, 2030, 2040, 2045, 2050, 2060]

    // Try Prowlarr first if configured and not skipped
    if (!skipProwlarr) {
      const prowlarrConfig = await ProwlarrConfig.query().where('syncEnabled', true).first()

      if (prowlarrConfig) {
        try {
          const prowlarrResults = await prowlarrService.searchMovies(
            {
              url: prowlarrConfig.baseUrl,
              apiKey: prowlarrConfig.apiKey,
            },
            {
              title: options.title,
              year: options.year,
              imdbId: options.imdbId,
              tmdbId: options.tmdbId,
              // Don't pass indexerIds to Prowlarr - our UUIDs don't match Prowlarr's numeric IDs
              limit: options.limit || 50,
            }
          )

          results.push(
            ...prowlarrResults.map((result) => {
              const cat = result.categories?.[0]
              return {
                id: result.guid,
                title: result.title,
                indexer: result.indexer,
                indexerId: String(result.indexerId),
                size: result.size,
                publishDate: result.publishDate,
                downloadUrl: result.downloadUrl,
                infoUrl: result.infoUrl,
                grabs: result.grabs,
                seeders: result.seeders,
                peers: result.leechers,
                protocol: result.protocol,
                source: 'prowlarr' as const,
                category: cat?.name,
                categoryId: cat?.id,
                mediaType: classifyMediaType(cat?.id),
                quality: this.detectVideoQuality(result.title),
              }
            })
          )
        } catch (error) {
          console.error('Prowlarr movie search failed:', error)
        }
      }
    }

    // Also search direct indexers
    const directIndexers = await Indexer.query().where('enabled', true)

    const directSearches = directIndexers.map(async (indexer) => {
      try {
        const config: NewznabIndexerConfig = {
          id: indexer.id,
          name: indexer.name,
          url: indexer.settings.baseUrl || '',
          apiKey: indexer.settings.apiKey || '',
          categories: movieCategories,
          enabled: indexer.enabled,
        }

        // Use movie-specific search with IMDB ID when available for precise matching
        let query = sanitizeSearchQuery(options.title)
        if (options.year) {
          query = `${query} ${options.year}`
        }

        let searchResults: NewznabSearchResult[] = []

        // Try movie-specific search with IMDB ID first for precise matching
        if (options.imdbId) {
          searchResults = await newznabService.searchMovies(config, {
            query,
            imdbId: options.imdbId,
            categories: movieCategories,
            limit: options.limit || 50,
          })
        }

        // Fall back to generic text search if movie search returned no results
        if (searchResults.length === 0) {
          searchResults = await newznabService.search(config, query, {
            categories: movieCategories,
            limit: options.limit || 50,
          })
        }

        return searchResults.map((result) => ({
          id: result.guid,
          title: result.title,
          indexer: result.indexer,
          indexerId: result.indexerId,
          size: result.size,
          publishDate: result.pubDate,
          downloadUrl: result.downloadUrl,
          infoUrl: result.infoUrl,
          grabs: result.grabs,
          seeders: result.seeders,
          peers: result.peers,
          protocol: 'usenet' as const,
          source: 'direct' as const,
          category: result.category,
          categoryId: result.categoryId,
          mediaType: classifyMediaType(result.categoryId),
          quality: this.detectVideoQuality(result.title),
        }))
      } catch (error) {
        console.error(`Movie search failed for indexer ${indexer.name}:`, error)
        return []
      }
    })

    const directResults = await Promise.all(directSearches)
    results.push(...directResults.flat())

    return results
  }

  /**
   * Search for TV shows/episodes across Prowlarr and direct indexers.
   * Supports alternate titles, date-based queries for daily shows, and
   * Newznab tvsearch with external IDs for direct indexers.
   */
  async searchTvShows(options: TvSearchOptions): Promise<UnifiedSearchResult[]> {
    // An alternate title that sanitizes to nothing (e.g. "老练律师") would search
    // for just "2024 S01E08" — and repeat the ID search on every indexer too.
    const seenQueries = new Set([sanitizeSearchQuery(options.title).toLowerCase()])
    const alternates = (options.alternateTitles || []).filter((title) => {
      const query = sanitizeSearchQuery(title).toLowerCase()
      if (!query || seenQueries.has(query)) return false
      seenQueries.add(query)
      return true
    })
    const allTitles = [options.title, ...alternates]
    const allResults: UnifiedSearchResult[] = []

    console.log('[IndexerManager] searchTvShows called:', {
      title: options.title,
      seriesType: options.seriesType,
      airDate: options.airDate,
      season: options.season,
      episode: options.episode,
      tvdbId: options.tvdbId,
      imdbId: options.imdbId,
      alternateTitles: options.alternateTitles,
    })

    // Track rate-limited indexers to skip them for subsequent alternate titles
    const rateLimitedIndexers = new Set<string>()

    let isFirstTitle = true
    for (const title of allTitles) {
      const titleResults = await this._searchTvShowsSingleTitle(
        { ...options, title },
        !isFirstTitle, // skip Prowlarr for alternate titles (it uses IDs internally)
        rateLimitedIndexers
      )
      allResults.push(...titleResults)
      isFirstTitle = false

      // If all indexers are rate-limited, stop trying alternate titles
      if (rateLimitedIndexers.size > 0) {
        const directIndexers = await Indexer.query().where('enabled', true)
        if (rateLimitedIndexers.size >= directIndexers.length) {
          console.log(
            `[IndexerManager] All indexers rate-limited, stopping alternate title search after "${title}"`
          )
          break
        }
      }
    }

    // Deduplicate by downloadUrl
    const seen = new Map<string, UnifiedSearchResult>()
    for (const result of allResults) {
      const key = result.downloadUrl
      if (!seen.has(key)) {
        seen.set(key, result)
      }
    }

    const deduped = Array.from(seen.values())

    console.log('[IndexerManager] searchTvShows results:', {
      totalBeforeDedup: allResults.length,
      totalAfterDedup: deduped.length,
      sampleTitles: deduped.slice(0, 5).map((r) => r.title),
    })

    if (deduped.length === 0) {
      const prowlarrConfig = await ProwlarrConfig.query().where('syncEnabled', true).first()
      const directIndexers = await Indexer.query().where('enabled', true)
      if (!prowlarrConfig && directIndexers.length === 0) {
        throw new Error(
          'No indexers configured. Please configure Prowlarr or add indexers in settings.'
        )
      }
    }

    // Sort by size (larger = better quality usually)
    return deduped.sort((a, b) => b.size - a.size)
  }

  private async _searchTvShowsSingleTitle(
    options: TvSearchOptions,
    skipProwlarr: boolean,
    rateLimitedIndexers: Set<string> = new Set()
  ): Promise<UnifiedSearchResult[]> {
    const results: UnifiedSearchResult[] = []

    // TV categories
    const tvCategories = [5000, 5010, 5020, 5030, 5040, 5045, 5050, 5060, 5070, 5080]

    // Try Prowlarr first if configured and not skipped
    if (!skipProwlarr) {
      const prowlarrConfig = await ProwlarrConfig.query().where('syncEnabled', true).first()

      if (prowlarrConfig) {
        try {
          const prowlarrResults = await prowlarrService.searchTvShows(
            {
              url: prowlarrConfig.baseUrl,
              apiKey: prowlarrConfig.apiKey,
            },
            {
              title: options.title,
              season: options.seriesType === 'daily' ? undefined : options.season,
              episode: options.seriesType === 'daily' ? undefined : options.episode,
              tvdbId: options.tvdbId,
              imdbId: options.imdbId,
              airDate: options.seriesType === 'daily' ? options.airDate : undefined,
              // Don't pass indexerIds to Prowlarr - our UUIDs don't match Prowlarr's numeric IDs
              limit: options.limit || 50,
            }
          )

          console.log(
            `[IndexerManager] Prowlarr tvsearch returned ${prowlarrResults.length} results`
          )
          if (prowlarrResults.length > 0) {
            console.log(
              '[IndexerManager] Prowlarr sample titles:',
              prowlarrResults.slice(0, 5).map((r) => r.title)
            )
          }

          results.push(
            ...prowlarrResults.map((result) => {
              const cat = result.categories?.[0]
              return {
                id: result.guid,
                title: result.title,
                indexer: result.indexer,
                indexerId: String(result.indexerId),
                size: result.size,
                publishDate: result.publishDate,
                downloadUrl: result.downloadUrl,
                infoUrl: result.infoUrl,
                grabs: result.grabs,
                seeders: result.seeders,
                peers: result.leechers,
                protocol: result.protocol,
                source: 'prowlarr' as const,
                category: cat?.name,
                categoryId: cat?.id,
                mediaType: classifyMediaType(cat?.id),
                quality: this.detectVideoQuality(result.title),
              }
            })
          )
        } catch (error) {
          console.error('Prowlarr TV search failed:', error)
        }
      }
    }

    // Also search direct indexers
    const directIndexers = await Indexer.query().where('enabled', true)

    const directSearches = directIndexers.map(async (indexer) => {
      // Skip indexers that are already rate-limited (per-call or class-level cooldown)
      if (rateLimitedIndexers.has(indexer.id) || this.isIndexerRateLimited(indexer.id)) {
        return []
      }

      try {
        const config: NewznabIndexerConfig = {
          id: indexer.id,
          name: indexer.name,
          url: indexer.settings.baseUrl || '',
          apiKey: indexer.settings.apiKey || '',
          categories: tvCategories,
          enabled: indexer.enabled,
        }

        // Try tvsearch with external IDs first, then fall back to text search
        let tvSearchResults: NewznabSearchResult[] = []

        if (options.tvdbId || options.imdbId) {
          try {
            tvSearchResults = await newznabService.searchTvShows(config, {
              tvdbId: options.tvdbId,
              imdbId: options.imdbId,
              season: options.seriesType === 'daily' ? undefined : options.season,
              episode: options.seriesType === 'daily' ? undefined : options.episode,
              airDate:
                options.seriesType === 'daily' && options.airDate ? options.airDate : undefined,
              categories: tvCategories,
              limit: options.limit || 50,
            })
            console.log(
              `[IndexerManager] ${indexer.name}: tvsearch by ID returned ${tvSearchResults.length} results`
            )
          } catch (err) {
            // If rate-limited, don't try fallback searches
            if (err instanceof RateLimitError) {
              console.log(`[IndexerManager] ${indexer.name}: rate limited (429), skipping`)
              rateLimitedIndexers.add(indexer.id)
              this.markIndexerRateLimited(indexer.id)
              return []
            }
            console.log(
              `[IndexerManager] ${indexer.name}: tvsearch by ID failed:`,
              err instanceof Error ? err.message : err
            )
          }
        }

        // Fall back to text-based search if ID search returned nothing
        if (tvSearchResults.length === 0) {
          const query = this._buildTvSearchQuery(options)
          console.log(`[IndexerManager] ${indexer.name}: falling back to text search: "${query}"`)
          try {
            tvSearchResults = await newznabService.searchTvShows(config, {
              query,
              categories: tvCategories,
              limit: options.limit || 50,
            })
            console.log(
              `[IndexerManager] ${indexer.name}: text tvsearch returned ${tvSearchResults.length} results`
            )
          } catch (err) {
            if (err instanceof RateLimitError) {
              console.log(`[IndexerManager] ${indexer.name}: rate limited (429), skipping`)
              rateLimitedIndexers.add(indexer.id)
              this.markIndexerRateLimited(indexer.id)
              return []
            }
            // tvsearch not supported, fall back to general search
            console.log(
              `[IndexerManager] ${indexer.name}: tvsearch not supported, using general search`
            )
            try {
              const searchResults = await newznabService.search(config, query, {
                categories: tvCategories,
                limit: options.limit || 50,
              })
              console.log(
                `[IndexerManager] ${indexer.name}: general search returned ${searchResults.length} results`
              )
              return this.mapNewznabTvResults(searchResults)
            } catch (generalErr) {
              if (generalErr instanceof RateLimitError) {
                console.log(`[IndexerManager] ${indexer.name}: rate limited (429), skipping`)
                rateLimitedIndexers.add(indexer.id)
                this.markIndexerRateLimited(indexer.id)
                return []
              }
              throw generalErr
            }
          }
        }

        return this.mapNewznabTvResults(tvSearchResults)
      } catch (error) {
        if (error instanceof RateLimitError) {
          rateLimitedIndexers.add(indexer.id)
          this.markIndexerRateLimited(indexer.id)
          return []
        }
        console.error(`TV search failed for indexer ${indexer.name}:`, error)
        return []
      }
    })

    const directResults = await Promise.all(directSearches)
    results.push(...directResults.flat())

    return results
  }

  /**
   * Build full text search query for TV shows
   */
  private _buildTvSearchQuery(options: TvSearchOptions): string {
    let query = sanitizeSearchQuery(options.title)
    // Include year to disambiguate reboots/remakes (e.g. "Scrubs 2026" vs "Scrubs")
    if (options.year) {
      query = `${query} ${options.year}`
    }
    if (options.seriesType === 'daily' && options.airDate) {
      // Daily shows: "Title 2024 01 15"
      query = `${query} ${options.airDate.replace(/-/g, ' ')}`
    } else if (options.season !== undefined) {
      query = `${query} S${String(options.season).padStart(2, '0')}`
      if (options.episode !== undefined) {
        query = `${query}E${String(options.episode).padStart(2, '0')}`
      }
    }
    return query
  }

  private mapNewznabTvResults(results: NewznabSearchResult[]): UnifiedSearchResult[] {
    return results.map((result) => ({
      id: result.guid,
      title: result.title,
      indexer: result.indexer,
      indexerId: result.indexerId,
      size: result.size,
      publishDate: result.pubDate,
      downloadUrl: result.downloadUrl,
      infoUrl: result.infoUrl,
      grabs: result.grabs,
      seeders: result.seeders,
      peers: result.peers,
      protocol: 'usenet' as const,
      source: 'direct' as const,
      category: result.category,
      categoryId: result.categoryId,
      mediaType: classifyMediaType(result.categoryId),
      quality: this.detectVideoQuality(result.title),
    }))
  }

  /**
   * Search for books across Prowlarr and direct indexers
   */
  async searchBooks(options: BookSearchOptions): Promise<UnifiedSearchResult[]> {
    const results: UnifiedSearchResult[] = []

    // Book/Ebook categories: 7000 (Books), 7010 (Mags), 7020 (EBook), 7030 (Comics), 7040 (Technical), 7050 (Other), 8010 (Audiobook)
    const bookCategories = [7000, 7010, 7020, 7030, 7040, 7050, 8010]

    // Try Prowlarr first if configured
    const prowlarrConfig = await ProwlarrConfig.query().where('syncEnabled', true).first()

    if (prowlarrConfig) {
      try {
        const prowlarrResults = await prowlarrService.searchBooks(
          {
            url: prowlarrConfig.baseUrl,
            apiKey: prowlarrConfig.apiKey,
          },
          {
            title: options.title,
            author: options.author,
            // Don't pass indexerIds to Prowlarr - our UUIDs don't match Prowlarr's numeric IDs
            limit: options.limit || 50,
          }
        )

        results.push(
          ...prowlarrResults.map((result) => {
            const cat = result.categories?.[0]
            return {
              id: result.guid,
              title: result.title,
              indexer: result.indexer,
              indexerId: String(result.indexerId),
              size: result.size,
              publishDate: result.publishDate,
              downloadUrl: result.downloadUrl,
              infoUrl: result.infoUrl,
              grabs: result.grabs,
              seeders: result.seeders,
              peers: result.leechers,
              protocol: result.protocol,
              source: 'prowlarr' as const,
              category: cat?.name,
              categoryId: cat?.id,
              mediaType: classifyMediaType(cat?.id),
            }
          })
        )
      } catch (error) {
        console.error('Prowlarr book search failed:', error)
      }
    }

    // Also search direct indexers
    const directIndexers = await Indexer.query().where('enabled', true)

    const directSearches = directIndexers.map(async (indexer) => {
      try {
        const config: NewznabIndexerConfig = {
          id: indexer.id,
          name: indexer.name,
          url: indexer.settings.baseUrl || '',
          apiKey: indexer.settings.apiKey || '',
          categories: bookCategories,
          enabled: indexer.enabled,
        }

        // Build search query
        let query = sanitizeSearchQuery(options.title)
        if (options.author) {
          query = `${sanitizeSearchQuery(options.author)} ${query}`
        }

        const searchResults = await newznabService.search(config, query, {
          categories: bookCategories,
          limit: options.limit || 50,
        })

        return searchResults.map((result) => ({
          id: result.guid,
          title: result.title,
          indexer: result.indexer,
          indexerId: result.indexerId,
          size: result.size,
          publishDate: result.pubDate,
          downloadUrl: result.downloadUrl,
          infoUrl: result.infoUrl,
          grabs: result.grabs,
          seeders: result.seeders,
          peers: result.peers,
          protocol: 'usenet' as const,
          source: 'direct' as const,
          category: result.category,
          categoryId: result.categoryId,
          mediaType: classifyMediaType(result.categoryId),
        }))
      } catch (error) {
        console.error(`Book search failed for indexer ${indexer.name}:`, error)
        return []
      }
    })

    const directResults = await Promise.all(directSearches)
    results.push(...directResults.flat())

    if (results.length === 0 && !prowlarrConfig && directIndexers.length === 0) {
      throw new Error(
        'No indexers configured. Please configure Prowlarr or add indexers in settings.'
      )
    }

    // Sort by size (larger files first)
    return results.sort((a, b) => b.size - a.size)
  }
}

export const indexerManager = new IndexerManager()
