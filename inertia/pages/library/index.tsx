import { sortLibrary, timestamp } from '@/lib/library_sort'
import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from '@/components/ui/select'
import {
  LibraryFiles,
  SaveFile,
  type SongFile,
  type BookEntry,
} from '@/components/library/library-files'
import { Head, Link, router, usePage, useRemember } from '@inertiajs/react'
import { AppLayout } from '@/components/layout'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Badge } from '@/components/ui/badge'
import { Card, CardContent } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { Tabs, TabsList, TabsTrigger, TabsContent } from '@/components/ui/tabs'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Checkbox } from '@/components/ui/checkbox'
import { Label } from '@/components/ui/label'
import { HugeiconsIcon } from '@hugeicons/react'
import {
  Add01Icon,
  Search01Icon,
  GridIcon,
  Menu01Icon,
  SortingIcon,
  MusicNote01Icon,
  Film01Icon,
  Tv01Icon,
  Book01Icon,
  MoreVerticalIcon,
  Delete02Icon,
  EyeIcon,
  CheckmarkCircle02Icon,
  Download01Icon,
  Clock01Icon,
  FolderSearchIcon,
} from '@hugeicons/core-free-icons'
import { Spinner } from '@/components/ui/spinner'
import { useState, useEffect, useCallback, useMemo, useRef } from 'react'
import { toast } from 'sonner'
import { useOperationTrackerContext } from '@/hooks/use_operation_tracker'
import {
  MediaStatusBadge,
  getMediaItemStatus,
  type MediaItemStatus,
} from '@/components/library/media-status-badge'
import { MediaListRow } from '@/components/library/media-list-row'

interface Artist {
  addedAt: string | null
  id: number
  name: string
  sortName: string
  musicbrainzId: string | null
  status: string
  artistType: string | null
  imageUrl: string | null
  /** Following new releases. An artist is never "requested"; its albums are. */
  monitored: boolean
  ownedAlbumCount: number
  requestedAlbumCount: number
  albumCount: number
  qualityProfile: { id: number; name: string } | null
}

interface Movie {
  addedAt: string | null
  genres: string[]
  fileAddedAt: string | null
  id: number
  tmdbId: string | null
  title: string
  year: number | null
  overview: string | null
  posterUrl: string | null
  status: string | null
  requested: boolean
  hasFile: boolean
  runtime: number | null
  rating: number | null
}

interface TvShow {
  addedAt: string | null
  genres: string[]
  rating: number | null
  id: number
  tmdbId: string | null
  title: string
  year: number | null
  overview: string | null
  posterUrl: string | null
  status: string | null
  network: string | null
  requested: boolean
  seasonCount: number
  episodeCount: number
  downloadedEpisodeCount: number
}

interface LibraryBook extends BookEntry {
  id: number
  title: string
  authorId: number
  authorName: string | null
  releaseDate: string | null
  coverUrl: string | null
  requested: boolean
  hasFile: boolean
  seriesName: string | null
  seriesPosition: number | null
  addedAt: string | null
}

interface QueueItem {
  id: number
  artistId: number | null
  albumId: number | null
  movieId: number | null
  tvShowId: number | null
  bookId: number | null
  progress: number
  status: string
}

type ViewMode = 'grid' | 'list'
type MediaType = 'music' | 'movies' | 'tv' | 'books' | 'missing'
type StatusFilter = 'all' | 'downloaded' | 'requested' | 'missing'

interface MissingItem {
  id: string
  type: 'album' | 'movie' | 'episode' | 'book'
  title: string
  subtitle?: string
  imageUrl?: string | null
  airDate?: string | null
}

const addedDate = new Intl.DateTimeFormat(undefined, { dateStyle: 'short' })

const MEDIA_TYPE_ORDER: MediaType[] = ['movies', 'tv', 'music', 'books', 'missing']

const MEDIA_TYPE_CONFIG: Record<
  MediaType,
  {
    label: string
    icon: typeof MusicNote01Icon
    addUrl: string
    itemLabel: string
    countLabel: string
    /**
     * Artwork shape. Films, shows and books are 2:3 posters — the ratio TMDB serves and
     * the one DESIGN.md specifies. Artists are square portraits, which is
     * what their detail heroes already use via MediaHero's posterAspect.
     */
    artworkAspect: string
  }
> = {
  movies: {
    label: 'Movies',
    icon: Film01Icon,
    addUrl: '/search?mode=movies',
    itemLabel: 'movie',
    countLabel: 'movies',
    artworkAspect: 'aspect-[2/3]',
  },
  tv: {
    label: 'TV Shows',
    icon: Tv01Icon,
    addUrl: '/search?mode=tv',
    itemLabel: 'show',
    countLabel: 'shows',
    artworkAspect: 'aspect-[2/3]',
  },
  music: {
    label: 'Music',
    icon: MusicNote01Icon,
    addUrl: '/search?mode=music&type=artist',
    itemLabel: 'artist',
    countLabel: 'artists',
    artworkAspect: 'aspect-square',
  },
  books: {
    label: 'Books',
    icon: Book01Icon,
    addUrl: '/search?mode=books',
    itemLabel: 'book',
    countLabel: 'books',
    artworkAspect: 'aspect-[2/3]',
  },
  missing: {
    label: 'Missing',
    icon: Clock01Icon,
    addUrl: '/search',
    itemLabel: 'item',
    countLabel: 'items',
    artworkAspect: 'aspect-[2/3]',
  },
}

export default function Library({ librarySorts = {} }: { librarySorts?: Record<string, string> }) {
  const [enabledMediaTypes, setEnabledMediaTypes] = useState<MediaType[]>(['movies'])
  const [songs, setSongs] = useState<SongFile[]>([])
  const [fileViews, setFileViews] = useState({ music: false, books: false })
  const [loadError, setLoadError] = useState(false)
  const [artists, setArtists] = useState<Artist[]>([])
  const [movies, setMovies] = useState<Movie[]>([])
  const [tvShows, setTvShows] = useState<TvShow[]>([])
  const [books, setBooks] = useState<LibraryBook[]>([])
  const [missingItems, setMissingItems] = useState<MissingItem[]>([])
  const [missingCounts, setMissingCounts] = useState({
    albums: 0,
    movies: 0,
    episodes: 0,
    books: 0,
  })
  const [searchingItems, setSearchingItems] = useState<Set<string>>(new Set())
  const [searchAllInProgress, setSearchAllInProgress] = useState(false)
  const [queue, setQueue] = useState<QueueItem[]>([])
  const [loading, setLoading] = useState(true)
  const [viewMode, setViewMode] = useState<ViewMode>('grid')
  const [searchQuery, setSearchQuery] = useState('')
  const [statusFilter, setStatusFilter] = useState<StatusFilter>('all')
  const { user } = usePage<{ user: { id: string } }>().props
  const [sorts, setSorts] = useRemember(librarySorts, `library.sorts.${user.id}`)
  const pendingSave = useRef(Promise.resolve())
  const [genre, setGenre] = useState('')
  // Read initial tab from URL (validate against known types to prevent crashes)
  const initialTab = (() => {
    if (typeof window === 'undefined') return 'movies' as MediaType
    const urlTab = new URLSearchParams(window.location.search).get('tab')
    return urlTab && MEDIA_TYPE_ORDER.includes(urlTab as MediaType)
      ? (urlTab as MediaType)
      : 'movies'
  })()
  const [activeTab, setActiveTabState] = useState<MediaType>(initialTab)

  const files = (activeTab === 'music' || activeTab === 'books') && fileViews[activeTab]
  const view = files ? `${activeTab}-files` : activeTab
  const sortBy = sorts[view] ?? ''
  const changeSort = (sort: string) => {
    setSorts((prev) => ({ ...prev, [view]: sort }))
    // Keep rapid selections in order even when a previous save is still in flight.
    pendingSave.current = pendingSave.current
      .then(async () => {
        const response = await fetch('/api/v1/user/library-sort', {
          method: 'PUT',
          headers: { 'Content-Type': 'application/json', 'Accept': 'application/json' },
          body: JSON.stringify({ view, sort }),
          keepalive: true,
        })
        if (!response.ok) throw new Error('Save failed')
      })
      .catch(() => {
        toast.error('Could not save your library sort order')
      })
  }

  useEffect(() => {
    setFileViews({
      music: localStorage.getItem('library.music') === 'files',
      books: localStorage.getItem('library.books') === 'files',
    })
  }, [])
  const changeView = (tab: 'music' | 'books', showFiles: boolean) => {
    setFileViews((prev) => ({ ...prev, [tab]: showFiles }))
    localStorage.setItem('library.' + tab, showFiles ? 'files' : 'titles')
    setStatusFilter('all')
  }

  // Sync active tab to URL and reset filters
  const setActiveTab = useCallback((tab: MediaType) => {
    setActiveTabState(tab)
    setGenre('')
    setSearchQuery('')
    setStatusFilter('all')
    const url = new URL(window.location.href)
    url.searchParams.set('tab', tab)
    router.replace({
      url: url.pathname + url.search + url.hash,
      preserveState: true,
      preserveScroll: true,
    })
  }, [])

  // Delete dialog state
  const [deleteDialogOpen, setDeleteDialogOpen] = useState(false)
  const [itemToDelete, setItemToDelete] = useState<{
    type: MediaType
    id: number
    name: string
  } | null>(null)
  const [deleteFiles, setDeleteFiles] = useState(false)
  const [deleting, setDeleting] = useState(false)

  // File deletion confirmation dialog state (for items with files)
  const [fileConfirmDialogOpen, setFileConfirmDialogOpen] = useState(false)
  const [itemWithFile, setItemWithFile] = useState<{
    type: MediaType
    id: number
    name: string
    hasFile?: boolean
  } | null>(null)
  const [deletingWithFile, setDeletingWithFile] = useState(false)

  // Library scan state
  const [scanning, setScanning] = useState(false)
  const { runBulk } = useOperationTrackerContext()

  // Enriching state
  const [enrichingItems, setEnrichingItems] = useState<Set<string>>(new Set())

  // Toggling request state
  const [togglingItems, setTogglingItems] = useState<Set<string>>(new Set())

  // Fetch enabled media types from settings
  useEffect(() => {
    const fetchSettings = async () => {
      try {
        const response = await fetch('/api/v1/settings')
        if (response.ok) {
          const data = await response.json()
          if (data.enabledMediaTypes?.length > 0) {
            // Add 'missing' tab as a special always-available option, sorted by canonical order
            const types = [...data.enabledMediaTypes, 'missing'].sort(
              (a: MediaType, b: MediaType) =>
                MEDIA_TYPE_ORDER.indexOf(a) - MEDIA_TYPE_ORDER.indexOf(b)
            ) as MediaType[]
            setEnabledMediaTypes(types)
            // Only override tab if no valid tab was provided via URL
            if (!types.includes(initialTab)) {
              setActiveTab(data.enabledMediaTypes[0])
            }
          }
        }
      } catch (error) {
        console.error('Failed to fetch settings:', error)
      }
    }
    fetchSettings()
  }, [])

  useEffect(() => {
    fetchData()
  }, [activeTab, files])

  const fetchData = async () => {
    setLoading(true)
    setLoadError(false)
    try {
      // Always fetch queue for status
      const queueRes = await fetch('/api/v1/queue')
      if (queueRes.ok) {
        setQueue(await queueRes.json())
      }

      // Fetch data based on active tab
      switch (activeTab) {
        case 'music': {
          const res = await fetch(files ? '/api/v1/tracks/files' : '/api/v1/artists')
          if (!res.ok) throw new Error('Music unavailable')
          if (files) setSongs(await res.json())
          else setArtists(await res.json())
          break
        }
        case 'movies': {
          const res = await fetch('/api/v1/movies')
          if (res.ok) setMovies(await res.json())
          break
        }
        case 'tv': {
          const res = await fetch('/api/v1/tvshows')
          if (res.ok) setTvShows(await res.json())
          break
        }
        case 'books': {
          // Requested and downloaded books only — not every work of every author
          const res = await fetch('/api/v1/books?library=1')
          if (!res.ok) throw new Error('Books unavailable')
          setBooks(await res.json())
          break
        }
        case 'missing': {
          // Fetch all missing items from all media types
          const [albumsRes, moviesRes, episodesRes, booksRes] = await Promise.all([
            fetch('/api/v1/albums/requested?limit=100'),
            fetch('/api/v1/movies/requested?limit=100'),
            fetch('/api/v1/tvshows/requested?limit=100'),
            fetch('/api/v1/books/requested?limit=100'),
          ])

          const combined: MissingItem[] = []

          if (albumsRes.ok) {
            const data = await albumsRes.json()
            setMissingCounts((prev) => ({ ...prev, albums: data.meta?.total || 0 }))
            combined.push(
              ...data.data.map((a: any) => ({
                id: `album-${a.id}`,
                type: 'album' as const,
                title: a.title,
                subtitle: a.artistName,
                imageUrl: a.imageUrl,
              }))
            )
          }

          if (moviesRes.ok) {
            const data = await moviesRes.json()
            setMissingCounts((prev) => ({ ...prev, movies: data.meta?.total || 0 }))
            combined.push(
              ...data.data.map((m: any) => ({
                id: `movie-${m.id}`,
                type: 'movie' as const,
                title: m.title,
                subtitle: m.year?.toString(),
                imageUrl: m.posterUrl,
              }))
            )
          }

          if (episodesRes.ok) {
            const data = await episodesRes.json()
            setMissingCounts((prev) => ({ ...prev, episodes: data.meta?.total || 0 }))
            combined.push(
              ...data.data.map((e: any) => ({
                id: `episode-${e.id}`,
                type: 'episode' as const,
                title: `S${String(e.seasonNumber).padStart(2, '0')}E${String(e.episodeNumber).padStart(2, '0')} - ${e.title}`,
                subtitle: e.tvShowTitle,
                imageUrl: e.posterUrl,
                airDate: e.airDate,
              }))
            )
          }

          if (booksRes.ok) {
            const data = await booksRes.json()
            setMissingCounts((prev) => ({ ...prev, books: data.meta?.total || 0 }))
            combined.push(
              ...data.data.map((b: any) => ({
                id: `book-${b.id}`,
                type: 'book' as const,
                title: b.title,
                subtitle: b.authorName,
                imageUrl: b.coverUrl,
              }))
            )
          }

          setMissingItems(combined)
          break
        }
      }
    } catch (error) {
      setLoadError(true)
      console.error('Failed to fetch data:', error)
    } finally {
      setLoading(false)
    }
  }

  const openDeleteDialog = (type: MediaType, id: number, name: string, e: React.MouseEvent) => {
    e.preventDefault()
    e.stopPropagation()
    setItemToDelete({ type, id, name })
    setDeleteFiles(false)
    setDeleteDialogOpen(true)
  }

  const handleDelete = async () => {
    if (!itemToDelete) return

    setDeleting(true)
    try {
      const endpoints: Partial<Record<MediaType, string>> = {
        music: 'artists',
        movies: 'movies',
        tv: 'tvshows',
        books: 'books',
      }

      const response = await fetch(
        `/api/v1/${endpoints[itemToDelete.type]}/${itemToDelete.id}?deleteFiles=${deleteFiles}`,
        {
          method: 'DELETE',
        }
      )

      if (response.ok) {
        toast.success(`${itemToDelete.name} removed from library`)

        // Update the appropriate state
        switch (itemToDelete.type) {
          case 'music':
            setArtists((prev) => prev.filter((a) => a.id !== itemToDelete.id))
            break
          case 'movies':
            setMovies((prev) => prev.filter((m) => m.id !== itemToDelete.id))
            break
          case 'tv':
            setTvShows((prev) => prev.filter((t) => t.id !== itemToDelete.id))
            break
          case 'books':
            setBooks((prev) => prev.filter((b) => b.id !== itemToDelete.id))
            break
        }

        setDeleteDialogOpen(false)
      } else {
        const error = await response.json()
        toast.error(
          error.error || `Could not remove ${itemToDelete.name} — it is still in your library.`
        )
      }
    } catch (error) {
      console.error('Failed to delete:', error)
      toast.error(`Could not reach the server. ${itemToDelete.name} was not removed — try again.`)
    } finally {
      setDeleting(false)
    }
  }

  // Scan library for the current media type
  const handleScanLibrary = async () => {
    if (scanning || activeTab === 'missing') return

    setScanning(true)

    // Map activeTab to root folder media type
    const mediaTypeMap: Record<MediaType, string> = {
      music: 'music',
      movies: 'movies',
      tv: 'tv',
      books: 'books',
      missing: '',
    }

    const mediaType = mediaTypeMap[activeTab]
    if (!mediaType) {
      setScanning(false)
      return
    }

    try {
      // First get root folders for this media type
      const rootFoldersRes = await fetch('/api/v1/rootfolders')
      if (!rootFoldersRes.ok) {
        toast.error('Could not load root folders — nothing was scanned. Try again in a moment.')
        return
      }

      const allRootFolders = await rootFoldersRes.json()
      const foldersToScan = allRootFolders.filter(
        (rf: { mediaType: string }) => rf.mediaType === mediaType
      )

      if (foldersToScan.length === 0) {
        toast.error(
          `No root folder is configured for ${MEDIA_TYPE_CONFIG[activeTab].label}. Add one in Settings → Media, then scan again.`
        )
        return
      }

      const results = await runBulk(
        `Scanning ${MEDIA_TYPE_CONFIG[activeTab].label} library`,
        foldersToScan.map((folder: { id: number; path: string }) => ({
          id: String(folder.id),
          label: folder.path,
          execute: async () => {
            const scanRes = await fetch(`/api/v1/rootfolders/${folder.id}/scan`, {
              method: 'POST',
            })

            if (!scanRes.ok) {
              const error = await scanRes.json()
              throw new Error(error.error || `Failed to start scan for: ${folder.path}`)
            }

            // Poll for completion
            let isScanning = true
            while (isScanning) {
              await new Promise((resolve) => setTimeout(resolve, 1000))

              const statusRes = await fetch(`/api/v1/rootfolders/${folder.id}/scan-status`)
              if (statusRes.ok) {
                const status = await statusRes.json()
                isScanning = status.isScanning
              } else {
                isScanning = false
              }
            }
          },
        }))
      )

      const failedCount = results.filter((r) => r.status === 'error').length
      if (failedCount > 0) {
        console.error(
          'Scan errors:',
          results.filter((r) => r.status === 'error')
        )
        toast.warning(
          `Scan finished, but ${failedCount} folder${failedCount === 1 ? '' : 's'} could not be read. Check the paths are mounted, then scan again.`
        )
      } else {
        toast.success('Library scan complete')
      }

      // Refresh the library data
      await fetchData()
    } catch (error) {
      console.error('Scan failed:', error)
      toast.error('Library scan failed. Check the root folder paths are readable, then scan again.')
    } finally {
      setScanning(false)
    }
  }

  // Handle enriching items
  const handleEnrich = async (
    mediaType: MediaType,
    id: number,
    name: string,
    e: React.MouseEvent
  ) => {
    e.preventDefault()
    e.stopPropagation()

    const itemKey = `${mediaType}-${id}`
    setEnrichingItems((prev) => new Set(prev).add(itemKey))

    const endpoints: Record<MediaType, string> = {
      music: 'artists',
      movies: 'movies',
      tv: 'tvshows',
      books: 'books',
      missing: '',
    }

    try {
      const response = await fetch(`/api/v1/${endpoints[mediaType]}/${id}/enrich`, {
        method: 'POST',
      })

      if (response.ok) {
        const data = await response.json()
        if (data.enriched) {
          toast.success(`${name} enriched successfully`)
          // Refresh the data
          fetchData()
        } else {
          toast.warning(
            data.message || `No metadata match for ${name}. Try renaming it to the release title.`
          )
        }
      } else {
        const error = await response.json()
        toast.error(error.error || `Could not fetch metadata for ${name}. Try again.`)
      }
    } catch (error) {
      console.error('Failed to enrich:', error)
      toast.error(`Could not reach the metadata provider — ${name} is unchanged.`)
    } finally {
      setEnrichingItems((prev) => {
        const next = new Set(prev)
        next.delete(itemKey)
        return next
      })
    }
  }

  // Handle toggling request status
  const handleToggleRequest = async (
    mediaType: MediaType,
    id: number,
    currentlyRequested: boolean,
    hasFile?: boolean,
    name?: string,
    e?: React.MouseEvent
  ) => {
    e?.preventDefault()
    e?.stopPropagation()

    // If unrequesting an item that has a file, show confirmation dialog
    if (currentlyRequested && hasFile) {
      setItemWithFile({ type: mediaType, id, name: name || 'this item', hasFile })
      setFileConfirmDialogOpen(true)
      return
    }

    const itemKey = `${mediaType}-${id}`
    setTogglingItems((prev) => new Set(prev).add(itemKey))

    // Use the appropriate endpoint based on media type
    const getEndpoint = () => {
      switch (mediaType) {
        case 'movies':
          return `/api/v1/movies/${id}/request`
        case 'books':
          return `/api/v1/books/${id}/request`
        case 'tv':
          return `/api/v1/tvshows/${id}`
        default:
          return ''
      }
    }

    const endpoint = getEndpoint()
    const isRequestEndpoint = mediaType === 'movies' || mediaType === 'books'

    try {
      const response = await fetch(endpoint, {
        method: isRequestEndpoint ? 'POST' : 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ requested: !currentlyRequested }),
      })

      const data = await response.json()

      if (response.ok) {
        // Check if item was deleted
        if (data.deleted) {
          toast.success('Removed from library')
          // Remove item from local state
          switch (mediaType) {
            case 'movies':
              setMovies((prev) => prev.filter((m) => m.id !== id))
              break
            case 'tv':
              setTvShows((prev) => prev.filter((t) => t.id !== id))
              break
            case 'books':
              setBooks((prev) => prev.filter((b) => b.id !== id))
              break
          }
        } else {
          toast.success(currentlyRequested ? 'Item unrequested' : 'Item requested')
          // Update local state
          switch (mediaType) {
            case 'movies':
              setMovies((prev) =>
                prev.map((m) => (m.id === id ? { ...m, requested: !currentlyRequested } : m))
              )
              break
            case 'tv':
              setTvShows((prev) =>
                prev.map((t) => (t.id === id ? { ...t, requested: !currentlyRequested } : t))
              )
              break
            case 'books':
              setBooks((prev) =>
                prev.map((b) => (b.id === id ? { ...b, requested: !currentlyRequested } : b))
              )
              break
          }
        }
      } else if (data.hasFile) {
        // Item has a file - show confirmation dialog
        setItemWithFile({ type: mediaType, id, name: name || 'this item', hasFile: true })
        setFileConfirmDialogOpen(true)
      } else {
        toast.error(
          data.error || `Could not update the request for ${name || 'this item'} — nothing changed.`
        )
      }
    } catch (error) {
      console.error('Failed to toggle request:', error)
      toast.error(
        `Could not reach the server — the request for ${name || 'this item'} is unchanged.`
      )
    } finally {
      setTogglingItems((prev) => {
        const next = new Set(prev)
        next.delete(itemKey)
        return next
      })
    }
  }

  // Handle deleting an item with its file
  const handleDeleteWithFile = async () => {
    if (!itemWithFile) return

    setDeletingWithFile(true)

    const getEndpoint = () => {
      switch (itemWithFile.type) {
        case 'movies':
          return `/api/v1/movies/${itemWithFile.id}?deleteFile=true`
        case 'books':
          return `/api/v1/books/${itemWithFile.id}?deleteFile=true`
        default:
          return ''
      }
    }

    const endpoint = getEndpoint()
    if (!endpoint) {
      toast.error('Deleting files is not supported for this media type.')
      setDeletingWithFile(false)
      return
    }

    try {
      const response = await fetch(endpoint, { method: 'DELETE' })

      if (response.ok) {
        toast.success('Removed from library and deleted files')
        // Remove item from local state
        switch (itemWithFile.type) {
          case 'movies':
            setMovies((prev) => prev.filter((m) => m.id !== itemWithFile.id))
            break
          case 'books':
            setBooks((prev) => prev.filter((b) => b.id !== itemWithFile.id))
            break
        }
        setFileConfirmDialogOpen(false)
        setItemWithFile(null)
      } else {
        const data = await response.json()
        toast.error(
          data.error ||
            `Could not delete ${itemWithFile.name}. The files are still on disk — try again.`
        )
      }
    } catch (error) {
      console.error('Failed to delete:', error)
      toast.error(`Could not reach the server. ${itemWithFile.name} was not deleted — try again.`)
    } finally {
      setDeletingWithFile(false)
    }
  }

  // Get status for items
  const getItemStatusInfo = (
    item: { requested?: boolean; hasFile?: boolean },
    downloadProgress?: number,
    downloadStatus?: string
  ): { status: MediaItemStatus; progress: number } => {
    return getMediaItemStatus(
      item,
      downloadProgress !== undefined
        ? { progress: downloadProgress, status: downloadStatus || 'downloading' }
        : null
    )
  }

  const query = searchQuery.trim().toLowerCase()
  const genres = useMemo(() => {
    const titles = activeTab === 'movies' ? movies : activeTab === 'tv' ? tvShows : []
    return [...new Set(titles.flatMap((title) => title.genres ?? []))].filter(Boolean).sort()
  }, [activeTab, movies, tvShows])

  const library = useMemo(() => {
    const matchesStatusFilter = (item: { requested?: boolean; hasFile?: boolean }) => {
      if (statusFilter === 'all') return true
      const { status } = getMediaItemStatus(item, null)
      return statusFilter === 'missing' ? status === 'none' : status === statusFilter
    }
    const matchesGenre = (item: Movie | TvShow) => !genre || item.genres?.includes(genre)
    const matchesTitle = (item: { title: string }) => item.title.toLowerCase().includes(query)
    const videoSorts = [
      { label: 'Newest Year', value: (item: Movie | TvShow) => item.year, descending: true },
      { label: 'Oldest Year', value: (item: Movie | TvShow) => item.year },
      { label: 'Highest Rated', value: (item: Movie | TvShow) => item.rating, descending: true },
    ]
    switch (activeTab) {
      case 'movies': {
        const items = movies.filter(matchesTitle).filter(matchesGenre).filter(matchesStatusFilter)
        return {
          type: 'movies' as const,
          ...sortLibrary<Movie>(
            items,
            sortBy,
            (m) => m.title,
            (m) => m.addedAt,
            [
              {
                label: 'Recently Imported',
                value: (m) => timestamp(m.fileAddedAt),
                descending: true,
              },
              ...videoSorts,
              { label: 'Shortest Runtime', value: (m) => m.runtime || null },
              { label: 'Longest Runtime', value: (m) => m.runtime || null, descending: true },
            ]
          ),
        }
      }
      case 'tv': {
        const items = tvShows
          .filter(matchesTitle)
          .filter(matchesGenre)
          .filter((show) =>
            matchesStatusFilter({
              requested: show.requested,
              hasFile: show.downloadedEpisodeCount > 0,
            })
          )
        return {
          type: 'tv' as const,
          ...sortLibrary<TvShow>(
            items,
            sortBy,
            (s) => s.title,
            (s) => s.addedAt,
            [
              ...videoSorts,
              { label: 'Episode Count', value: (s) => s.episodeCount, descending: true },
            ]
          ),
        }
      }
      case 'music': {
        if (files) {
          const items = songs.filter((song) =>
            [song.title, song.artist, song.album, song.path, song.format]
              .join(' ')
              .toLowerCase()
              .includes(query)
          )
          return {
            type: 'songs' as const,
            ...sortLibrary(
              items,
              sortBy,
              (s) => s.title,
              (s) => s.addedAt,
              [
                { label: 'Artist', value: (s) => s.artist },
                { label: 'Album', value: (s) => s.album },
                { label: 'File Size', value: (s) => s.size, descending: true },
              ]
            ),
          }
        }
        const items = artists.filter((artist) => artist.name.toLowerCase().includes(query))
        return {
          type: 'music' as const,
          ...sortLibrary(
            items,
            sortBy,
            (a) => a.sortName || a.name,
            (a) => a.addedAt,
            [{ label: 'Album Count', value: (a) => a.albumCount, descending: true }]
          ),
        }
      }
      case 'books': {
        const items = books
          .filter(
            (book) =>
              (!files || book.file) &&
              [book.title, book.authorName, book.seriesName, book.file?.path, book.file?.format]
                .join(' ')
                .toLowerCase()
                .includes(query)
          )
          .filter(matchesStatusFilter)
        return {
          type: 'books' as const,
          ...sortLibrary(
            items,
            sortBy,
            (b) => b.title,
            (b) => (files ? b.file?.addedAt : b.addedAt),
            [
              { label: 'Author', value: (b) => b.authorName },
              { label: 'Newest Year', value: (b) => b.releaseDate, descending: true },
              { label: 'Oldest Year', value: (b) => b.releaseDate },
              ...(files
                ? [
                    {
                      label: 'File Size',
                      value: (b: LibraryBook) => b.file?.size,
                      descending: true,
                    },
                  ]
                : []),
            ]
          ),
        }
      }
      case 'missing': {
        const items = missingItems.filter((item) =>
          [item.title, item.subtitle, item.type].join(' ').toLowerCase().includes(query)
        )
        return {
          type: 'missing' as const,
          ...sortLibrary(items, sortBy, (item) => item.title, null, [
            { label: 'Media Type', value: (item) => item.type },
          ]),
        }
      }
    }
  }, [
    activeTab,
    files,
    movies,
    tvShows,
    songs,
    artists,
    books,
    missingItems,
    query,
    genre,
    statusFilter,
    sortBy,
  ])

  const getTotalCount = () => {
    switch (activeTab) {
      case 'music':
        return files ? songs.length : artists.length
      case 'movies':
        return movies.length
      case 'tv':
        return tvShows.length
      case 'books':
        return files ? books.filter((b) => b.file).length : books.length
      case 'missing':
        return 0
    }
  }

  const hasActiveFilters = query !== '' || statusFilter !== 'all' || genre !== ''

  const renderEmptyState = () => {
    return (
      <div className="flex flex-col items-center justify-center py-12 text-center">
        <div className="rounded-full bg-muted p-4 mb-4">
          <HugeiconsIcon icon={config.icon} className="h-6 w-6 text-muted-foreground" />
        </div>
        <h3 className="text-lg font-medium mb-2">
          {hasActiveFilters
            ? `No ${config.countLabel} match this filter`
            : files
              ? 'No files on disk yet'
              : `Your ${config.label.toLowerCase()} library is empty`}
        </h3>
        <p className="text-sm text-muted-foreground mb-4 max-w-sm">
          {hasActiveFilters
            ? 'Nothing in the library matches the current filters. Clear them to see everything again.'
            : files
              ? 'Downloaded files will appear here after import.'
              : `Nothing has been added yet. Search for a ${config.itemLabel} to put it in the library.`}
        </p>
        {hasActiveFilters ? (
          <Button
            variant="outline"
            onClick={() => {
              setSearchQuery('')
              setGenre('')
              setStatusFilter('all')
            }}
          >
            Clear filters
          </Button>
        ) : (
          <Button asChild>
            <Link href={config.addUrl}>
              <HugeiconsIcon icon={Add01Icon} className="h-4 w-4" />
              Add {config.itemLabel.charAt(0).toUpperCase() + config.itemLabel.slice(1)}
            </Link>
          </Button>
        )}
      </div>
    )
  }

  // Track failed images
  const [failedImages, setFailedImages] = useState<Set<string>>(new Set())

  const handleImageError = useCallback((key: string) => {
    setFailedImages((prev) => new Set(prev).add(key))
  }, [])

  // Render grid item for any media type
  const renderGridItem = (item: {
    id: number
    name: string
    imageUrl: string | null
    subtitle?: string
    sortDetail?: string
    detailUrl: string
    requested?: boolean
    hasFile?: boolean
    mediaType: MediaType
    externalId?: string | null
    downloadedEpisodeCount?: number
  }) => {
    const config = MEDIA_TYPE_CONFIG[item.mediaType]
    const imageKey = `${item.mediaType}-${item.id}`
    const showImage = item.imageUrl && !failedImages.has(imageKey)
    const queueItem = queue.find((q) => {
      switch (item.mediaType) {
        case 'music':
          return q.artistId === item.id
        case 'movies':
          return q.movieId === item.id
        case 'tv':
          return q.tvShowId === item.id
        case 'books':
          return q.bookId === item.id
      }
    })
    const isDownloading = !!queueItem
    // Shows and artists are containers: status lives on episodes and albums, so
    // the card itself is never "not requested"
    const isContainer = item.mediaType === 'tv' || item.mediaType === 'music'
    const isNotRequested = !isContainer && !item.requested && !item.hasFile && !isDownloading
    const isToggling = togglingItems.has(imageKey)

    // Get status info
    const { status, progress } = getItemStatusInfo(item, queueItem?.progress, queueItem?.status)

    return (
      <Card
        key={imageKey}
        className="py-0 gap-0 overflow-hidden cursor-pointer group relative transition-colors duration-150 ease-out hover:border-primary has-[a:focus-visible]:border-primary has-[a:focus-visible]:ring-ring/50 has-[a:focus-visible]:ring-[3px]"
      >
        <Link href={item.detailUrl} className="block outline-none">
          <div className={`${config.artworkAspect} bg-muted relative`}>
            {showImage ? (
              <img
                src={item.imageUrl!}
                alt={item.name}
                className={`w-full h-full object-cover transition-all duration-200 ease-out ${
                  isNotRequested
                    ? 'grayscale opacity-60 group-hover:grayscale-0 group-hover:opacity-100'
                    : ''
                }`}
                loading="lazy"
                onError={() => handleImageError(imageKey)}
              />
            ) : (
              <div
                className={`w-full h-full flex items-center justify-center transition-all duration-200 ease-out ${
                  isNotRequested ? 'opacity-40 group-hover:opacity-60' : ''
                }`}
              >
                <HugeiconsIcon icon={config.icon} className="h-10 w-10 text-muted-foreground/40" />
              </div>
            )}
          </div>
          <CardContent
            className={`p-3 transition-opacity duration-200 ease-out ${isNotRequested ? 'opacity-60 group-hover:opacity-100' : ''}`}
          >
            <h3 className="text-sm font-medium truncate group-hover:text-primary transition-colors duration-150 ease-out">
              {item.name}
            </h3>
            {item.subtitle && (
              <p className="readout text-xs text-muted-foreground truncate">{item.subtitle}</p>
            )}
            {item.sortDetail && (
              <p className="readout text-xs text-muted-foreground">{item.sortDetail}</p>
            )}
            {item.downloadedEpisodeCount !== undefined && (
              <p className="text-xs text-muted-foreground truncate flex items-center gap-1">
                <HugeiconsIcon
                  icon={Download01Icon}
                  className="h-3 w-3 shrink-0 text-status-complete-ink"
                />
                <span className="readout">{item.downloadedEpisodeCount}</span> on disk
              </p>
            )}
          </CardContent>
        </Link>
        {/* Status indicator - outside Link to prevent navigation on click */}
        {status !== 'none' && (
          <div className="absolute top-2 right-2 z-10">
            <MediaStatusBadge
              status={status}
              progress={progress}
              size="sm"
              isToggling={isToggling}
              onToggleRequest={() =>
                handleToggleRequest(
                  item.mediaType,
                  item.id,
                  item.requested ?? false,
                  item.hasFile,
                  item.name
                )
              }
              showRequestButton={false}
            />
          </div>
        )}
        {/* More menu */}
        <div className="absolute top-2 left-2 opacity-0 group-hover:opacity-100 focus-within:opacity-100 transition-opacity duration-150 ease-out z-10">
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button
                variant="secondary"
                size="icon-sm"
                aria-label={`More actions for ${item.name}`}
                className="bg-background/90 ring-1 ring-black/40 ring-inset"
                onClick={(e) => e.preventDefault()}
              >
                <HugeiconsIcon icon={MoreVerticalIcon} className="h-4 w-4" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="start">
              <DropdownMenuItem asChild>
                <Link href={item.detailUrl}>
                  <HugeiconsIcon icon={EyeIcon} className="h-4 w-4" />
                  View Details
                </Link>
              </DropdownMenuItem>
              {!item.externalId && (
                <>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem
                    onClick={(e) => handleEnrich(item.mediaType, item.id, item.name, e)}
                    disabled={enrichingItems.has(`${item.mediaType}-${item.id}`)}
                  >
                    <HugeiconsIcon
                      icon={Search01Icon}
                      className={`h-4 w-4 ${enrichingItems.has(`${item.mediaType}-${item.id}`) ? 'animate-spin' : ''}`}
                    />
                    {enrichingItems.has(`${item.mediaType}-${item.id}`)
                      ? 'Enriching…'
                      : item.mediaType === 'music'
                        ? 'Enrich from MusicBrainz'
                        : item.mediaType === 'books'
                          ? 'Enrich from OpenLibrary'
                          : 'Enrich from TMDB'}
                  </DropdownMenuItem>
                </>
              )}
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      </Card>
    )
  }

  // Render list item for any media type
  const renderListItem = (item: {
    id: number
    name: string
    imageUrl: string | null
    subtitle?: string
    sortDetail?: string
    detailUrl: string
    requested?: boolean
    hasFile?: boolean
    mediaType: MediaType
    bookFileId?: string
    badges?: string[]
    externalId?: string | null
    downloadedEpisodeCount?: number
  }) => {
    const config = MEDIA_TYPE_CONFIG[item.mediaType]
    const imageKey = `${item.mediaType}-${item.id}`
    const queueItem = queue.find((q) => {
      switch (item.mediaType) {
        case 'music':
          return q.artistId === item.id
        case 'movies':
          return q.movieId === item.id
        case 'tv':
          return q.tvShowId === item.id
        case 'books':
          return q.bookId === item.id
      }
    })
    const isDownloading = !!queueItem
    // Shows and artists are containers: status lives on episodes and albums, so
    // the card itself is never "not requested"
    const isContainer = item.mediaType === 'tv' || item.mediaType === 'music'
    const isNotRequested = !isContainer && !item.requested && !item.hasFile && !isDownloading
    const isToggling = togglingItems.has(imageKey)

    // Get status info
    const { status, progress } = getItemStatusInfo(item, queueItem?.progress, queueItem?.status)

    return (
      <MediaListRow
        key={imageKey}
        href={item.detailUrl}
        artworkAspect={config.artworkAspect}
        icon={config.icon}
        imageUrl={item.imageUrl}
        imageFailed={failedImages.has(imageKey)}
        onImageError={() => handleImageError(imageKey)}
        mutedArtwork={isNotRequested}
        title={item.name}
        subtitle={[item.subtitle, item.sortDetail].filter(Boolean).join(' • ')}
        subtitleClassName="readout"
        meta={
          item.downloadedEpisodeCount !== undefined ? (
            <p className="text-muted-foreground flex items-center gap-1 truncate text-xs">
              <HugeiconsIcon
                icon={Download01Icon}
                className="text-status-complete-ink h-3 w-3 shrink-0"
              />
              <span className="readout">{item.downloadedEpisodeCount}</span> episode
              {item.downloadedEpisodeCount !== 1 ? 's' : ''} on disk
            </p>
          ) : undefined
        }
        actions={
          <>
            {item.bookFileId && (
              <SaveFile kind="books" fileId={item.bookFileId} title={item.name} />
            )}
            {status !== 'none' && (
              <MediaStatusBadge
                status={status}
                progress={progress}
                size="tiny"
                isToggling={isToggling}
                onToggleRequest={() =>
                  handleToggleRequest(
                    item.mediaType,
                    item.id,
                    item.requested ?? false,
                    item.hasFile,
                    item.name
                  )
                }
                showRequestButton={false}
              />
            )}
            {item.badges?.map((badge, i) => (
              <Badge key={i} variant="outline">
                {badge}
              </Badge>
            ))}
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button variant="ghost" size="icon" className="h-8 w-8">
                  <HugeiconsIcon icon={MoreVerticalIcon} className="h-4 w-4" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuItem asChild>
                  <Link href={item.detailUrl}>
                    <HugeiconsIcon icon={EyeIcon} className="h-4 w-4" />
                    View Details
                  </Link>
                </DropdownMenuItem>
                {!item.externalId && (
                  <>
                    <DropdownMenuSeparator />
                    <DropdownMenuItem
                      onClick={(e) => handleEnrich(item.mediaType, item.id, item.name, e)}
                      disabled={enrichingItems.has(`${item.mediaType}-${item.id}`)}
                    >
                      <HugeiconsIcon
                        icon={Search01Icon}
                        className={`h-4 w-4 ${enrichingItems.has(`${item.mediaType}-${item.id}`) ? 'animate-spin' : ''}`}
                      />
                      {enrichingItems.has(`${item.mediaType}-${item.id}`)
                        ? 'Enriching…'
                        : item.mediaType === 'music'
                          ? 'Enrich from MusicBrainz'
                          : item.mediaType === 'books'
                            ? 'Enrich from OpenLibrary'
                            : 'Enrich from TMDB'}
                    </DropdownMenuItem>
                  </>
                )}
              </DropdownMenuContent>
            </DropdownMenu>
          </>
        }
      />
    )
  }

  const renderMusicContent = (items: Artist[]) => {
    if (items.length === 0) return renderEmptyState()

    // Like a show's "N on disk": what the artist has, then what is still wanted.
    const describe = (artist: Artist) => {
      const parts = [
        `${artist.ownedAlbumCount} ${artist.ownedAlbumCount === 1 ? 'album' : 'albums'}`,
      ]
      if (artist.requestedAlbumCount > 0) parts.push(`${artist.requestedAlbumCount} wanted`)
      else if (artist.monitored && artist.ownedAlbumCount === 0) parts.push('following')
      return parts.join(' • ')
    }

    if (viewMode === 'grid') {
      return (
        <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 gap-4">
          {items.map((artist) =>
            renderGridItem({
              id: artist.id,
              name: artist.name,
              imageUrl: artist.imageUrl,
              subtitle: describe(artist),
              detailUrl: `/artist/${artist.id}`,
              mediaType: 'music',
              externalId: artist.musicbrainzId,
            })
          )}
        </div>
      )
    }

    return (
      <div className="space-y-2">
        {items.map((artist) =>
          renderListItem({
            id: artist.id,
            name: artist.name,
            imageUrl: artist.imageUrl,
            subtitle: `${describe(artist)}${artist.artistType ? ` • ${artist.artistType}` : ''}`,
            detailUrl: `/artist/${artist.id}`,
            mediaType: 'music',
            badges: [
              ...(artist.monitored ? ['Following'] : []),
              ...(artist.qualityProfile ? [artist.qualityProfile.name] : []),
            ],
            externalId: artist.musicbrainzId,
          })
        )}
      </div>
    )
  }

  const videoSortDetail = (item: Movie | TvShow) => {
    if (library.sort === 'Recently Added' || library.sort === 'Oldest Added') {
      const time = timestamp(item.addedAt)
      if (time !== null) return `Added ${addedDate.format(time)}`
    } else if (library.sort === 'Recently Imported' && 'fileAddedAt' in item) {
      const time = timestamp(item.fileAddedAt)
      if (time !== null) return `Imported ${addedDate.format(time)}`
    } else if (library.sort === 'Highest Rated' && item.rating) {
      return `${Number(item.rating).toFixed(1)}/10`
    }
  }

  const renderVideosContent = (items: Movie[] | TvShow[]) => {
    if (items.length === 0) return renderEmptyState()

    const videos = items.map((item) => {
      const common = {
        id: item.id,
        name: item.title,
        imageUrl: item.posterUrl,
        externalId: item.tmdbId,
        sortDetail: videoSortDetail(item),
      }
      // A show's request status is managed on its episodes.
      if ('seasonCount' in item) {
        return {
          ...common,
          subtitle: `${item.seasonCount} season${item.seasonCount !== 1 ? 's' : ''} • ${item.episodeCount} episodes`,
          detailUrl: `/tvshow/${item.id}`,
          mediaType: 'tv' as const,
          badges: [item.network, item.status].filter(Boolean) as string[],
          downloadedEpisodeCount: item.downloadedEpisodeCount,
        }
      }
      return {
        ...common,
        subtitle: [item.year, item.runtime && `${item.runtime} min`].filter(Boolean).join(' • '),
        detailUrl: `/movie/${item.id}`,
        requested: item.requested,
        hasFile: item.hasFile,
        mediaType: 'movies' as const,
        badges: item.status ? [item.status] : [],
      }
    })

    if (viewMode === 'grid') {
      return (
        <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 gap-4">
          {videos.map(renderGridItem)}
        </div>
      )
    }
    return <div className="space-y-2">{videos.map(renderListItem)}</div>
  }

  const renderBooksContent = (items: LibraryBook[]) => {
    if (items.length === 0) return renderEmptyState()
    if (files) return <LibraryFiles items={items} />

    const describe = (book: LibraryBook) =>
      [book.authorName, book.releaseDate?.slice(0, 4), book.file?.format?.toUpperCase()]
        .filter(Boolean)
        .join(' • ') || undefined

    if (viewMode === 'grid') {
      return (
        <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 gap-4">
          {items.map((book) =>
            renderGridItem({
              id: book.id,
              name: book.title,
              imageUrl: book.coverUrl,
              subtitle: describe(book),
              detailUrl: `/book/${book.id}`,
              requested: book.requested,
              hasFile: book.hasFile,
              mediaType: 'books',
            })
          )}
        </div>
      )
    }

    return (
      <div className="space-y-2">
        {items.map((book) =>
          renderListItem({
            id: book.id,
            name: book.title,
            imageUrl: book.coverUrl,
            subtitle: describe(book),
            detailUrl: `/book/${book.id}`,
            requested: book.requested,
            hasFile: book.hasFile,
            mediaType: 'books',
            bookFileId: book.file?.id,
            badges: book.seriesName
              ? [`${book.seriesName}${book.seriesPosition ? ` #${book.seriesPosition}` : ''}`]
              : [],
          })
        )}
      </div>
    )
  }

  const renderMissingContent = (items: MissingItem[]) => {
    if (items.length === 0 && hasActiveFilters) return renderEmptyState()
    if (missingItems.length === 0) {
      return (
        <div className="flex flex-col items-center justify-center py-12 text-center">
          <div className="rounded-full bg-muted p-4 mb-4">
            <HugeiconsIcon
              icon={CheckmarkCircle02Icon}
              className="h-6 w-6 text-status-complete-ink"
              aria-hidden="true"
            />
          </div>
          <h3 className="text-lg font-medium mb-2">Nothing is missing</h3>
          <p className="text-sm text-muted-foreground max-w-sm">
            Every requested album, movie, episode and book is already on disk. New requests will
            appear here while they wait for a release.
          </p>
        </div>
      )
    }

    const getTypeIcon = (type: MissingItem['type']) => {
      switch (type) {
        case 'album':
          return MusicNote01Icon
        case 'movie':
          return Film01Icon
        case 'episode':
          return Tv01Icon
        case 'book':
          return Book01Icon
      }
    }

    const getTypeLabel = (type: MissingItem['type']) => {
      switch (type) {
        case 'album':
          return 'Album'
        case 'movie':
          return 'Movie'
        case 'episode':
          return 'Episode'
        case 'book':
          return 'Book'
      }
    }

    const handleSearch = async (item: MissingItem): Promise<boolean> => {
      const [type, id] = item.id.split('-')
      let endpoint = ''
      switch (type) {
        case 'album':
          endpoint = `/api/v1/albums/${id}/search`
          break
        case 'movie':
          endpoint = `/api/v1/movies/${id}/search`
          break
        case 'episode':
          endpoint = `/api/v1/tvshows/0/episodes/${id}/search`
          break
        case 'book':
          endpoint = `/api/v1/books/${id}/search`
          break
      }

      setSearchingItems((prev) => new Set(prev).add(item.id))
      try {
        const res = await fetch(endpoint, { method: 'POST' })
        if (res.ok) {
          const data = await res.json()
          if (data.grabbed) {
            toast.success(`Download started for ${item.title}`)
            setMissingItems((prev) => prev.filter((i) => i.id !== item.id))
            return true
          } else {
            toast.info(
              `No release matched ${item.title}. It stays monitored and will be retried automatically.`
            )
            return false
          }
        } else {
          toast.error(`Search failed for ${item.title}. Check your indexers, then search again.`)
          return false
        }
      } catch (error) {
        toast.error(`Could not reach the server — ${item.title} was not searched.`)
        return false
      } finally {
        setSearchingItems((prev) => {
          const next = new Set(prev)
          next.delete(item.id)
          return next
        })
      }
    }

    const handleSearchAll = async () => {
      setSearchAllInProgress(true)
      let grabbed = 0
      let failed = 0
      for (const item of items) {
        const success = await handleSearch(item)
        if (success) grabbed++
        else failed++
      }
      setSearchAllInProgress(false)
      if (grabbed > 0) {
        toast.success(`Started ${grabbed} download${grabbed > 1 ? 's' : ''}`)
      }
      if (failed > 0 && grabbed === 0) {
        toast.info('No releases matched any missing item. They stay monitored and will be retried.')
      }
    }

    return (
      <div className="space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-muted-foreground">
            {missingCounts.albums > 0 && (
              <span>
                <span className="readout">{missingCounts.albums}</span> albums
              </span>
            )}
            {missingCounts.movies > 0 && (
              <span>
                <span className="readout">{missingCounts.movies}</span> movies
              </span>
            )}
            {missingCounts.episodes > 0 && (
              <span>
                <span className="readout">{missingCounts.episodes}</span> episodes
              </span>
            )}
            {missingCounts.books > 0 && (
              <span>
                <span className="readout">{missingCounts.books}</span> books
              </span>
            )}
          </div>
          <Button
            variant="outline"
            size="sm"
            onClick={handleSearchAll}
            disabled={searchAllInProgress || items.length === 0}
          >
            {searchAllInProgress ? (
              <Spinner className="h-4 w-4" />
            ) : (
              <HugeiconsIcon icon={Search01Icon} className="h-4 w-4" />
            )}
            {query ? 'Search Matches' : 'Search All'}
          </Button>
        </div>
        <div className="space-y-2">
          {items.map((item) => {
            const isSearching = searchingItems.has(item.id)
            return (
              <div
                key={item.id}
                className="flex items-center gap-3 p-3 rounded-xl border border-border bg-card hover:bg-accent transition-colors duration-150 ease-out"
              >
                <div className="h-12 w-12 rounded-lg overflow-hidden bg-muted flex-shrink-0">
                  {item.imageUrl ? (
                    <img src={item.imageUrl} alt="" className="h-full w-full object-cover" />
                  ) : (
                    <div className="h-full w-full flex items-center justify-center">
                      <HugeiconsIcon
                        icon={getTypeIcon(item.type)}
                        className="h-5 w-5 text-muted-foreground/40"
                      />
                    </div>
                  )}
                </div>
                <div className="flex-1 min-w-0">
                  <div className="text-sm font-medium truncate">{item.title}</div>
                  <div className="text-xs text-muted-foreground flex items-center gap-2 min-w-0">
                    <Badge variant="outline" className="shrink-0">
                      {getTypeLabel(item.type)}
                    </Badge>
                    {item.subtitle && <span className="truncate">{item.subtitle}</span>}
                  </div>
                </div>
                <Button
                  variant="ghost"
                  size="sm"
                  className="shrink-0"
                  aria-label={isSearching ? 'Searching' : `Search releases for ${item.title}`}
                  onClick={() => handleSearch(item)}
                  disabled={isSearching}
                >
                  {isSearching ? (
                    <Spinner className="h-4 w-4" />
                  ) : (
                    <HugeiconsIcon icon={Search01Icon} className="h-4 w-4" />
                  )}
                  <span className="hidden sm:inline">{isSearching ? 'Searching…' : 'Search'}</span>
                </Button>
              </div>
            )
          })}
        </div>
      </div>
    )
  }

  const renderContent = () => {
    switch (library.type) {
      case 'songs':
        return library.items.length ? <LibraryFiles items={library.items} /> : renderEmptyState()
      case 'music':
        return renderMusicContent(library.items)
      case 'movies':
      case 'tv':
        return renderVideosContent(library.items)
      case 'books':
        return renderBooksContent(library.items)
      case 'missing':
        return renderMissingContent(library.items)
    }
  }

  const renderSkeleton = () => (
    <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 gap-4">
      {Array.from({ length: 12 }).map((_, i) => (
        <Card key={i} className="py-0 gap-0 overflow-hidden">
          <Skeleton className="aspect-[2/3] rounded-none" />
          <CardContent className="p-3">
            <Skeleton className="h-4 w-3/4 mb-2" />
            <Skeleton className="h-3 w-1/2" />
          </CardContent>
        </Card>
      ))}
    </div>
  )

  const config = {
    ...MEDIA_TYPE_CONFIG[activeTab],
    ...(files && { countLabel: 'files' }),
    ...(activeTab === 'music' &&
      files && { addUrl: '/search?mode=music&type=track', itemLabel: 'song' }),
  }
  const totalCount = getTotalCount()

  return (
    <AppLayout
      title="Library"
      actions={
        <Button asChild>
          <Link href={config.addUrl}>
            <HugeiconsIcon icon={Add01Icon} className="h-4 w-4" />
            {activeTab === 'music' && files ? 'Find a song' : 'Add'}
          </Link>
        </Button>
      }
    >
      <Head title="Library" />

      <div className="space-y-6">
        {/* Media type tabs - only show enabled types */}
        <Tabs value={activeTab} onValueChange={(value) => setActiveTab(value as MediaType)}>
          <div className="flex flex-col lg:flex-row lg:flex-wrap gap-4 items-start lg:items-center justify-between">
            <TabsList className="max-w-full justify-start overflow-x-auto">
              {enabledMediaTypes.map((type) => {
                const typeConfig = MEDIA_TYPE_CONFIG[type]
                return (
                  <TabsTrigger
                    key={type}
                    value={type}
                    className="gap-2 max-sm:px-1.5 max-sm:text-xs max-sm:[&_svg]:hidden"
                  >
                    <HugeiconsIcon icon={typeConfig.icon} className="h-4 w-4" />
                    {typeConfig.label}
                  </TabsTrigger>
                )
              })}
            </TabsList>

            {/* Toolbar */}
            <div className="flex items-center gap-2 flex-wrap">
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button variant="outline" aria-label={`Sort by ${library.sort}`}>
                    <HugeiconsIcon icon={SortingIcon} className="h-4 w-4" />
                    <span>{sortBy ? library.sort : 'Sort'}</span>
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  <DropdownMenuRadioGroup value={library.sort} onValueChange={changeSort}>
                    {library.options.map((option) => (
                      <DropdownMenuRadioItem key={option} value={option} closeOnClick>
                        {option}
                      </DropdownMenuRadioItem>
                    ))}
                  </DropdownMenuRadioGroup>
                </DropdownMenuContent>
              </DropdownMenu>

              {!files && activeTab !== 'missing' && (
                <div className="flex items-center rounded-md border border-border">
                  <Button
                    variant={viewMode === 'grid' ? 'secondary' : 'ghost'}
                    size="icon"
                    aria-pressed={viewMode === 'grid'}
                    aria-label="Grid view"
                    onClick={() => setViewMode('grid')}
                    className="rounded-r-none"
                  >
                    <HugeiconsIcon icon={GridIcon} className="h-4 w-4" />
                  </Button>
                  <Button
                    variant={viewMode === 'list' ? 'secondary' : 'ghost'}
                    size="icon"
                    aria-pressed={viewMode === 'list'}
                    aria-label="List view"
                    onClick={() => setViewMode('list')}
                    className="rounded-l-none"
                  >
                    <HugeiconsIcon icon={Menu01Icon} className="h-4 w-4" />
                  </Button>
                </div>
              )}

              {/* Scan Library button - hidden on missing tab */}
              {activeTab !== 'missing' && (
                <Button
                  variant="outline"
                  aria-label="Scan Library"
                  onClick={handleScanLibrary}
                  disabled={scanning}
                >
                  {scanning ? (
                    <Spinner className="h-4 w-4" />
                  ) : (
                    <HugeiconsIcon icon={FolderSearchIcon} className="h-4 w-4" />
                  )}
                  <span className={files ? undefined : 'hidden sm:inline'}>
                    {scanning ? 'Scanning…' : 'Scan Library'}
                  </span>
                </Button>
              )}
            </div>
          </div>

          {/* Search and status filter bar */}
          <div className="flex flex-col sm:flex-row sm:flex-wrap sm:items-center gap-2 mt-4">
            {(activeTab === 'music' || activeTab === 'books') && (
              <div
                className="flex items-center gap-1 self-start rounded-lg bg-muted p-1"
                role="group"
                aria-label="Browse by"
              >
                {[false, true].map((value) => (
                  <Button
                    key={String(value)}
                    size="sm"
                    variant="ghost"
                    className={
                      files === value ? 'bg-background text-foreground' : 'text-muted-foreground'
                    }
                    aria-pressed={files === value}
                    onClick={() => changeView(activeTab, value)}
                  >
                    {value ? 'Files' : activeTab === 'music' ? 'Artists' : 'Titles'}
                  </Button>
                ))}
              </div>
            )}
            <div className="relative w-full sm:w-80">
              <HugeiconsIcon
                icon={Search01Icon}
                className="absolute left-3 top-1/2 -translate-y-1/2 h-4 w-4 text-muted-foreground pointer-events-none"
                aria-hidden="true"
              />
              <Input
                aria-label={`Filter ${config.label.toLowerCase()}`}
                placeholder={
                  files
                    ? activeTab === 'music'
                      ? 'Song, artist, album or filename…'
                      : 'Title, author or filename…'
                    : `Filter ${config.label.toLowerCase()}…`
                }
                value={searchQuery}
                onChange={(e) => setSearchQuery(e.target.value)}
                className="pl-9"
              />
            </div>
            {(genres.length > 0 || genre) && (
              <Select
                value={genre}
                onValueChange={(value) => setGenre(typeof value === 'string' ? value : '')}
              >
                <SelectTrigger aria-label="Filter by genre" className="sm:w-44">
                  <SelectValue className="block truncate">{genre || 'All genres'}</SelectValue>
                </SelectTrigger>
                <SelectPopup>
                  <SelectItem value="">All genres</SelectItem>
                  {genres.map((value) => (
                    <SelectItem key={value} value={value}>
                      {value}
                    </SelectItem>
                  ))}
                </SelectPopup>
              </Select>
            )}
            {!files && activeTab !== 'missing' && activeTab !== 'music' && (
              <div className="flex items-center gap-2 flex-wrap">
                {(['all', 'downloaded', 'requested', 'missing'] as StatusFilter[]).map((filter) => (
                  <Button
                    key={filter}
                    variant={statusFilter === filter ? 'default' : 'outline'}
                    aria-pressed={statusFilter === filter}
                    onClick={() => setStatusFilter(filter)}
                    className="capitalize max-sm:px-2 max-sm:text-xs"
                  >
                    {filter}
                  </Button>
                ))}
              </div>
            )}
          </div>

          {/* Tab content */}
          {enabledMediaTypes.map((type) => (
            <TabsContent key={type} value={type} className="mt-6">
              {loading ? (
                renderSkeleton()
              ) : loadError ? (
                <div role="alert">
                  Couldn’t load the library.{' '}
                  <Button variant="outline" onClick={fetchData}>
                    Retry
                  </Button>
                </div>
              ) : (
                renderContent()
              )}
            </TabsContent>
          ))}
        </Tabs>

        {/* Stats bar */}
        {!loading && !loadError && totalCount > 0 && (
          <div className="text-xs text-muted-foreground text-center">
            Showing <span className="readout">{library.items.length}</span> of{' '}
            <span className="readout">{totalCount}</span> {config.countLabel}
          </div>
        )}
      </div>

      {/* Delete confirmation dialog */}
      <Dialog open={deleteDialogOpen} onOpenChange={setDeleteDialogOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Remove {itemToDelete?.name}</DialogTitle>
            <DialogDescription>
              Are you sure you want to remove this{' '}
              {itemToDelete ? MEDIA_TYPE_CONFIG[itemToDelete.type].itemLabel : 'item'} from your
              library? This action cannot be undone.
            </DialogDescription>
          </DialogHeader>

          <div className="py-4">
            <div className="flex items-center space-x-2">
              <Checkbox
                id="deleteFiles"
                checked={deleteFiles}
                onCheckedChange={(checked) => setDeleteFiles(checked as boolean)}
              />
              <Label htmlFor="deleteFiles" className="text-sm font-normal cursor-pointer">
                Also delete downloaded files from disk
              </Label>
            </div>
            {deleteFiles && (
              <p className="text-sm text-destructive mt-2">
                Warning: This will permanently delete all downloaded files.
              </p>
            )}
          </div>

          <DialogFooter>
            <Button variant="outline" onClick={() => setDeleteDialogOpen(false)}>
              Cancel
            </Button>
            <Button variant="destructive" onClick={handleDelete} disabled={deleting}>
              {deleting ? (
                <>
                  <Spinner className="h-4 w-4" />
                  Removing...
                </>
              ) : (
                'Remove'
              )}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* File deletion confirmation dialog */}
      <Dialog
        open={fileConfirmDialogOpen}
        onOpenChange={(open) => {
          setFileConfirmDialogOpen(open)
          if (!open) setItemWithFile(null)
        }}
      >
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Remove from library?</DialogTitle>
            <DialogDescription>
              <span className="font-medium">{itemWithFile?.name}</span> has downloaded files. This
              will permanently delete the files from disk and remove the item from your library.
            </DialogDescription>
          </DialogHeader>

          <DialogFooter>
            <Button
              variant="outline"
              onClick={() => {
                setFileConfirmDialogOpen(false)
                setItemWithFile(null)
              }}
            >
              Cancel
            </Button>
            <Button
              variant="destructive"
              onClick={handleDeleteWithFile}
              disabled={deletingWithFile}
            >
              {deletingWithFile ? (
                <>
                  <Spinner className="h-4 w-4" />
                  Deleting...
                </>
              ) : (
                'Delete Files & Remove'
              )}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </AppLayout>
  )
}
