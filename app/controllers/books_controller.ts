import type { HttpContext } from '@adonisjs/core/http'
import Book from '#models/book'
import BookFile from '#models/book_file'
import Author from '#models/author'
import vine from '@vinejs/vine'
import { DateTime } from 'luxon'
import { openLibraryService } from '#services/metadata/openlibrary_service'
import { libraryCleanupService } from '#services/library/library_cleanup_service'
import * as fs from 'node:fs/promises'
import * as path from 'node:path'

const bookValidator = vine.compile(
  vine.object({
    openlibraryId: vine.string().optional(),
    authorId: vine.string().optional(),
    authorKey: vine.string().optional(), // OpenLibrary author key
    authorName: vine.string().optional(),
    title: vine.string().minLength(1),
    rootFolderId: vine.string(),
    qualityProfileId: vine.string().optional(),
    requested: vine.boolean().optional(),
  })
)

export default class BooksController {
  async index({ request, response }: HttpContext) {
    const authorId = request.input('authorId')
    // `library=1` is the Books library: requested or downloaded books only, not
    // every work in the bibliographies of the authors we know.
    const libraryOnly = ['1', 'true'].includes(String(request.input('library', '')))

    let query = Book.query().preload('author').preload('bookFile').orderBy('sortTitle', 'asc')

    if (authorId) {
      query = query.where('authorId', authorId)
    }
    if (libraryOnly) {
      query = query.where((q) => q.where('requested', true).orWhere('hasFile', true))
    }

    const books = await query

    return response.json(
      books.map((book) => ({
        id: book.id,
        title: book.title,
        authorId: book.authorId,
        authorName: book.author?.name,
        releaseDate: book.releaseDate?.toISODate(),
        coverUrl: book.coverUrl,
        file: book.bookFile
          ? {
              id: book.bookFile.id,
              path: book.bookFile.relativePath,
              size: Number(book.bookFile.sizeBytes),
              format: book.bookFile.format,
              addedAt: book.bookFile.dateAdded?.toISO() ?? book.bookFile.createdAt.toISO(),
            }
          : null,
        requested: book.requested,
        hasFile: book.hasFile,
        seriesName: book.seriesName,
        seriesPosition: book.seriesPosition,
        addedAt: book.addedAt?.toISO() ?? book.createdAt.toISO(),
      }))
    )
  }

  async search({ request, response }: HttpContext) {
    const query = request.input('q', '')

    if (!query) {
      return response.badRequest({ error: 'Search query is required' })
    }

    try {
      const results = await openLibraryService.searchBooks(query)

      // Check which books are already in library
      const keys = results.map((r) => r.key)
      const existing = await Book.query()
        .whereIn('openlibraryId', keys)
        .where((q) => q.where('requested', true).orWhere('hasFile', true))
      const existingKeys = new Set(existing.map((b) => b.openlibraryId))

      return response.json(
        results.map((book) => ({
          openlibraryId: book.key,
          title: book.title,
          authorName: book.authorName[0] || 'Unknown',
          authorKey: book.authorKey[0],
          year: book.firstPublishYear,
          coverUrl: openLibraryService.getCoverUrl(book.coverId, 'M'),
          inLibrary: existingKeys.has(book.key),
        }))
      )
    } catch (error) {
      console.error('OpenLibrary search error:', error)
      return response.badRequest({ error: 'Failed to search books' })
    }
  }

  async store({ request, response }: HttpContext) {
    const data = await request.validateUsing(bookValidator)

    // The book may already be known from its author's bibliography. Requesting
    // it then just flips the flag; only a book that is already requested or
    // downloaded is a conflict.
    if (data.openlibraryId) {
      const existing = await Book.query().where('openlibraryId', data.openlibraryId).first()
      if (existing) {
        if (existing.requested || existing.hasFile || data.requested === false) {
          return response.conflict({ error: 'Book already in library', id: existing.id })
        }
        existing.merge({ requested: true, addedAt: existing.addedAt ?? DateTime.now() })
        await existing.save()
        this.searchInBackground(existing.id)
        return response.json({ id: existing.id, title: existing.title })
      }
    }

    // Find or create author
    let author: Author | null = null

    if (data.authorId) {
      author = await Author.find(data.authorId)
      if (!author) {
        return response.badRequest({ error: 'Author not found' })
      }
    } else if (data.authorKey) {
      // Try to find existing author by OpenLibrary key
      const cleanKey = data.authorKey.startsWith('/authors/')
        ? data.authorKey
        : `/authors/${data.authorKey}`
      author = await Author.query().where('openlibraryId', cleanKey).first()

      if (!author) {
        // Create the author from OpenLibrary
        try {
          const olAuthor = await openLibraryService.getAuthor(cleanKey)
          if (olAuthor) {
            author = await Author.create({
              openlibraryId: olAuthor.key,
              name: olAuthor.name,
              sortName: olAuthor.name.split(' ').reverse().join(', '),
              overview: olAuthor.bio,
              imageUrl: openLibraryService.getAuthorPhotoUrl(olAuthor.photoId, 'L'),
              rootFolderId: data.rootFolderId,
              qualityProfileId: data.qualityProfileId,
              monitored: false,
              addedAt: DateTime.now(),
            })
          }
        } catch (error) {
          console.error('Failed to fetch author from OpenLibrary:', error)
        }

        // Fallback: create author with just the name if OpenLibrary fetch failed
        if (!author && data.authorName) {
          author = await Author.create({
            openlibraryId: cleanKey,
            name: data.authorName,
            sortName: data.authorName.split(' ').reverse().join(', '),
            rootFolderId: data.rootFolderId,
            qualityProfileId: data.qualityProfileId,
            monitored: false,
            addedAt: DateTime.now(),
          })
        }
      }
    }

    if (!author) {
      return response.badRequest({ error: 'Author ID or author key is required' })
    }

    let bookData: any = {
      authorId: author.id,
      title: data.title,
      sortTitle: data.title.toLowerCase().replace(/^(the|a|an)\s+/i, ''),
      requested: data.requested ?? true,
      hasFile: false,
      addedAt: DateTime.now(),
    }

    if (data.openlibraryId) {
      try {
        const olData = await openLibraryService.getBook(data.openlibraryId)
        if (olData) {
          bookData = {
            ...bookData,
            openlibraryId: olData.key,
            title: olData.title,
            sortTitle: olData.title.toLowerCase().replace(/^(the|a|an)\s+/i, ''),
            overview: olData.description,
            coverUrl: openLibraryService.getCoverUrl(olData.coverId, 'L'),
            genres: olData.subjects || [],
          }

          // Try to get edition details (ISBN, page count, etc.)
          const editions = await openLibraryService.getBookEditions(data.openlibraryId, 1)
          if (editions.length > 0) {
            const edition = editions[0]
            bookData.isbn = edition.isbn10
            bookData.isbn13 = edition.isbn13
            bookData.pageCount = edition.numberOfPages
            bookData.publisher = edition.publishers?.[0]
            if (edition.publishDate) {
              const year = Number.parseInt(edition.publishDate.match(/\d{4}/)?.[0] || '0')
              if (year > 0) {
                bookData.releaseDate = DateTime.fromObject({ year })
              }
            }
          }
        }
      } catch (error) {
        console.error('Failed to fetch OpenLibrary data:', error)
      }
    }

    const book = await Book.create(bookData)

    if (data.requested ?? true) {
      this.searchInBackground(book.id)
    }

    return response.created({
      id: book.id,
      title: book.title,
    })
  }

  async show({ params, response }: HttpContext) {
    const book = await Book.query()
      .where('id', params.id)
      .preload('author', (query) => {
        query.preload('qualityProfile').preload('rootFolder')
      })
      .preload('bookFile')
      .first()

    if (!book) {
      return response.notFound({ error: 'Book not found' })
    }

    return response.json({
      id: book.id,
      openlibraryId: book.openlibraryId,
      isbn: book.isbn,
      isbn13: book.isbn13,
      title: book.title,
      overview: book.overview,
      releaseDate: book.releaseDate?.toISODate(),
      pageCount: book.pageCount,
      publisher: book.publisher,
      coverUrl: book.coverUrl,
      rating: book.rating,
      genres: book.genres,
      seriesName: book.seriesName,
      seriesPosition: book.seriesPosition,
      requested: book.requested,
      hasFile: book.hasFile,
      author: book.author,
      qualityProfile: book.author?.qualityProfile
        ? { name: book.author.qualityProfile.name }
        : null,
      rootFolder: book.author?.rootFolder ? { path: book.author.rootFolder.path } : null,
      bookFile: book.bookFile
        ? {
            id: book.bookFile.id,
            path: book.bookFile.relativePath,
            size: book.bookFile.sizeBytes,
            format: book.bookFile.format,
            downloadUrl: `/api/v1/files/books/${book.bookFile.id}/download`,
          }
        : null,
    })
  }

  async update({ params, request, response }: HttpContext) {
    const book = await Book.find(params.id)
    if (!book) {
      return response.notFound({ error: 'Book not found' })
    }

    const { requested } = request.only(['requested'])

    if (requested !== undefined) book.requested = requested

    await book.save()

    return response.json({ id: book.id, title: book.title, requested: book.requested })
  }

  async destroy({ params, request, response }: HttpContext) {
    const book = await Book.query()
      .where('id', params.id)
      .preload('author', (query) => query.preload('rootFolder'))
      .preload('bookFile')
      .first()

    if (!book) {
      return response.notFound({ error: 'Book not found' })
    }

    const deleteFile = request.input('deleteFile') === 'true'
    let fileDeleted = false
    const authorId = book.authorId

    // If book has a file and deleteFile is requested, delete the file first
    if (deleteFile && book.bookFile && book.author?.rootFolder) {
      const absolutePath = path.join(book.author.rootFolder.path, book.bookFile.relativePath)
      const folderPath = path.dirname(absolutePath)

      try {
        await fs.unlink(absolutePath)
        console.log(`[BooksController] Deleted book file: ${absolutePath}`)
        fileDeleted = true

        // Try to remove the folder if empty
        try {
          const remainingFiles = await fs.readdir(folderPath)
          if (remainingFiles.length === 0) {
            await fs.rmdir(folderPath)
            console.log(`[BooksController] Removed empty folder: ${folderPath}`)
          }
        } catch {
          // Folder might not be empty or other error, ignore
        }
      } catch (error) {
        console.error(`[BooksController] Failed to delete file: ${absolutePath}`, error)
        // Continue with record deletion even if file deletion fails
      }

      // Delete the BookFile record
      await BookFile.query().where('id', book.bookFile.id).delete()
    }

    await book.delete()

    // Check if author should be removed
    await libraryCleanupService.removeAuthorIfEmpty(authorId)

    return response.json({ id: book.id, deleted: true, fileDeleted })
  }

  async setWanted({ params, request, response }: HttpContext) {
    const book = await Book.find(params.id)
    if (!book) {
      return response.notFound({ error: 'Book not found' })
    }

    const { requested } = request.only(['requested'])
    const newStatus = requested ?? true

    if (!newStatus) {
      // A downloaded book is removed through DELETE, which asks about the file.
      if (book.hasFile) {
        return response.badRequest({
          error: 'Book has downloaded files',
          hasFile: true,
          message: 'Use DELETE endpoint with deleteFile=true to remove files and record',
        })
      }

      // Unrequesting keeps the book: it stays in the author's bibliography,
      // ready to be requested again, and simply leaves the Books library.
      book.requested = false
      await book.save()
      return response.json({ id: book.id, requested: false })
    }

    book.requested = true
    book.addedAt = book.addedAt ?? DateTime.now()
    await book.save()

    if (!book.hasFile) {
      this.searchInBackground(book.id)
    }

    return response.json({ id: book.id, requested: book.requested })
  }

  private searchInBackground(bookId: string) {
    import('#services/tasks/requested_search_task').then(({ requestedSearchTask }) => {
      requestedSearchTask.searchSingleBook(bookId).catch((error) => {
        console.error('Failed to trigger search for book:', error)
      })
    })
  }

  /**
   * Get requested (missing) books
   */
  async requested({ request, response }: HttpContext) {
    const page = request.input('page', 1)
    const limit = request.input('limit', 50)

    const books = await Book.query()
      .where('requested', true)
      .where('hasFile', false)
      .preload('author')
      .orderBy('createdAt', 'desc')
      .paginate(page, limit)

    return response.json({
      data: books.all().map((book) => ({
        id: book.id,
        title: book.title,
        authorId: book.authorId,
        authorName: book.author?.name,
        openlibraryId: book.openlibraryId,
        releaseDate: book.releaseDate?.toISODate(),
        coverUrl: book.coverUrl,
        seriesName: book.seriesName,
        seriesPosition: book.seriesPosition,
      })),
      meta: {
        total: books.total,
        perPage: books.perPage,
        currentPage: books.currentPage,
        lastPage: books.lastPage,
      },
    })
  }

  /**
   * Search for releases on indexers for this book
   */
  async searchReleases({ params, request, response }: HttpContext) {
    const book = await Book.query().where('id', params.id).preload('author').first()

    if (!book) {
      return response.notFound({ error: 'Book not found' })
    }

    try {
      const { indexerManager } = await import('#services/indexers/indexer_manager')

      const results = await indexerManager.searchBooks({
        title: book.title,
        author: book.author?.name,
        limit: Math.min(Number(request.input('limit', 100)) || 100, 100),
      })

      const { annotateReleases, sortAnnotated } =
        await import('#services/quality/release_annotator')
      const { default: QualityProfile } = await import('#models/quality_profile')
      const profile = book.author?.qualityProfileId
        ? await QualityProfile.find(book.author.qualityProfileId)
        : null

      const { isBookRelease } = await import('#utils/release_match')
      const releases = await annotateReleases(results, 'books', profile)
      const annotated = releases.map((r) =>
        isBookRelease(String(r.title), book.author?.name, book.title)
          ? r
          : {
              ...r,
              accepted: false,
              rejections: ['Not this book (collection, box set or other title)', ...r.rejections],
            }
      )
      return response.json(sortAnnotated(annotated))
    } catch (error) {
      return response.badRequest({
        error: error instanceof Error ? error.message : 'Failed to search releases',
      })
    }
  }

  async download({ params, response }: HttpContext) {
    const book = await Book.query().where('id', params.id).preload('author').first()

    if (!book) {
      return response.notFound({ error: 'Book not found' })
    }

    // Check if there's already an active download for this book
    const { default: Download } = await import('#models/download')
    const existingDownload = await Download.query()
      .where('bookId', book.id)
      .whereIn('status', ['queued', 'downloading', 'paused', 'importing'])
      .first()

    if (existingDownload) {
      return response.conflict({
        error: 'Book already has an active download',
        downloadId: existingDownload.id,
        status: existingDownload.status,
      })
    }

    try {
      const { indexerManager } = await import('#services/indexers/indexer_manager')
      const { downloadManager } = await import('#services/download_clients/download_manager')

      const { requestedSearchTask } = await import('#services/tasks/requested_search_task')

      const results = await indexerManager.searchBooks({
        title: book.title,
        author: book.author?.name,
        limit: 25,
      })

      if (results.length === 0) {
        return response.notFound({ error: 'No releases found for this book' })
      }

      // Select best release using quality profile and size limits
      const selection = await requestedSearchTask.selectBestReleaseForBook(book, results)
      const bestResult = selection.release

      if (!bestResult) {
        return response.notFound({
          error: selection.reason ?? 'No releases matching quality profile and size limits',
        })
      }

      const download = await downloadManager.grab({
        title: bestResult.title,
        downloadUrl: bestResult.downloadUrl,
        size: bestResult.size,
        bookId: book.id,
        indexerId: bestResult.indexerId,
        indexerName: bestResult.indexer,
        guid: bestResult.id,
      })

      return response.created({
        id: download.id,
        title: download.title,
        status: download.status,
        release: {
          title: bestResult.title,
          indexer: bestResult.indexer,
          size: bestResult.size,
        },
      })
    } catch (error) {
      return response.badRequest({
        error: error instanceof Error ? error.message : 'Failed to search and download',
      })
    }
  }

  /**
   * Trigger immediate search for a book
   */
  async searchNow({ params, response }: HttpContext) {
    const book = await Book.find(params.id)
    if (!book) {
      return response.notFound({ error: 'Book not found' })
    }

    try {
      const { requestedSearchTask } = await import('#services/tasks/requested_search_task')
      const result = await requestedSearchTask.searchSingleBook(book.id)
      return response.json({
        found: result.found,
        grabbed: result.grabbed,
        error: result.error,
      })
    } catch (error) {
      return response.internalServerError({
        error: error instanceof Error ? error.message : 'Search failed',
      })
    }
  }

  /**
   * Enrich book with OpenLibrary metadata
   */
  async enrich({ params, response }: HttpContext) {
    const book = await Book.find(params.id)
    if (!book) {
      return response.notFound({ error: 'Book not found' })
    }

    if (book.openlibraryId) {
      return response.badRequest({
        error: 'Book already has an OpenLibrary ID. Use refresh instead.',
      })
    }

    // Search OpenLibrary for this book
    const results = await openLibraryService.searchBooks(book.title)
    if (results.length === 0) {
      return response.json({
        id: book.id,
        title: book.title,
        enriched: false,
        message: 'No matching book found on OpenLibrary',
      })
    }

    // Find best match (exact title match preferred)
    const exactMatch = results.find((r) => r.title.toLowerCase() === book.title.toLowerCase())
    const best = exactMatch || results[0]

    // Fetch full details from OpenLibrary
    try {
      const olData = await openLibraryService.getBook(best.key)
      if (!olData) {
        return response.json({
          id: book.id,
          title: book.title,
          enriched: false,
          message: 'Failed to fetch book details from OpenLibrary',
        })
      }

      book.merge({
        openlibraryId: olData.key,
        overview: olData.description || book.overview,
        coverUrl: openLibraryService.getCoverUrl(olData.coverId, 'L') || book.coverUrl,
        genres: olData.subjects || book.genres,
      })

      // Try to get edition details (ISBN, page count, etc.)
      const editions = await openLibraryService.getBookEditions(best.key, 1)
      if (editions.length > 0) {
        const edition = editions[0]
        if (edition.isbn10) book.isbn = edition.isbn10
        if (edition.isbn13) book.isbn13 = edition.isbn13
        if (edition.numberOfPages) book.pageCount = edition.numberOfPages
        if (edition.publishers?.[0]) book.publisher = edition.publishers[0]
        if (edition.publishDate) {
          const year = Number.parseInt(edition.publishDate.match(/\d{4}/)?.[0] || '0')
          if (year > 0) {
            book.releaseDate = DateTime.fromObject({ year })
          }
        }
      }

      await book.save()

      return response.json({
        id: book.id,
        title: book.title,
        openlibraryId: book.openlibraryId,
        enriched: true,
      })
    } catch (error) {
      console.error(`Failed to enrich book ${book.id}:`, error)
      return response.internalServerError({
        error: 'Failed to fetch book details from OpenLibrary',
      })
    }
  }

  /**
   * Delete the book file from disk and database
   */
  async deleteFile({ params, response }: HttpContext) {
    const book = await Book.query()
      .where('id', params.id)
      .preload('author', (query) => query.preload('rootFolder'))
      .preload('bookFile')
      .first()

    if (!book) {
      return response.notFound({ error: 'Book not found' })
    }

    if (!book.bookFile) {
      return response.notFound({ error: 'Book has no file' })
    }

    if (!book.author?.rootFolder) {
      return response.badRequest({ error: 'Author has no root folder configured' })
    }

    const absolutePath = path.join(book.author.rootFolder.path, book.bookFile.relativePath)
    const folderPath = path.dirname(absolutePath)

    try {
      // Delete the file from disk
      await fs.unlink(absolutePath)
      console.log(`[BooksController] Deleted book file: ${absolutePath}`)

      // Try to remove the author folder if empty
      try {
        const remainingFiles = await fs.readdir(folderPath)
        if (remainingFiles.length === 0) {
          await fs.rmdir(folderPath)
          console.log(`[BooksController] Removed empty folder: ${folderPath}`)
        }
      } catch {
        // Folder might not be empty or other error, ignore
      }
    } catch (error) {
      console.error(`[BooksController] Failed to delete file: ${absolutePath}`, error)
      // Continue with database cleanup even if file deletion fails
    }

    // Delete the BookFile record
    await BookFile.query().where('id', book.bookFile.id).delete()

    // Update book hasFile flag
    book.hasFile = false
    await book.save()

    return response.json({
      message: 'File deleted successfully',
      bookId: book.id,
    })
  }
}
