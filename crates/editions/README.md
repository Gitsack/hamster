# More formats

These formats live in the existing libraries. A `kind` on the author, book or movie record tells them apart. Sports, games and software are out of scope.

| Format | Library | Online source | Release matching |
| --- | --- | --- | --- |
| Anime | TV | TMDB, including alternative titles | `[Group] Title - 27`, counted across regular seasons, as well as `S02E03` |
| Audiobooks | Books | Audible catalog | Author and title with audio markers. M4B, MP3 and FLAC |
| Comics | Books | ComicVine (free API key) | Series and issue number |
| Manga | Books | MangaDex | Series and volume, or chapter as `c1100` |
| Magazines | Books | None | Series with date, month or issue and year |
| Music videos | Movies | MusicBrainz | Artist and song |

- Add titles under **Search → Books** or **Search → Movies**. A series is one entry with its issues below. Open **⋯ → Manage issues** to add numbers, refresh the list or see which issues your indexers offer.
- Series added from an online source are followed. New issues are requested when background jobs are enabled.
- The series title must match the name used in release titles.
- Anime is detected for Japanese animation when a show is added or refreshed from TMDB. Change it under **⋯ → Anime matching**. Absolute numbers are counted from the episodes in the library. A show whose release numbering differs from TMDB can be off.
- An audiobook can be one file or many parts. Each part remembers its own playback position.
- Without online artwork, the cover comes from the file: the first page of a CBZ, CBR, CB7, EPUB or PDF, embedded audiobook artwork, or a video frame. MangaDex covers pass through the server because MangaDex forbids hotlinking.
- **Read** opens CBZ, CBR, CB7 and PDF files in the browser, one page at a time or as a vertical strip. Manga starts right to left. Layout, direction and fit are remembered per series on the device, the page per user. Arrow keys and taps on the outer thirds turn pages, a tap in the middle hides the controls. EPUB files can only be downloaded.
- The Audible catalog API is unofficial and may change. Every format can also be added by hand.
